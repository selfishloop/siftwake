using System.Buffers;
using System.Buffers.Binary;
using System.Diagnostics;

namespace Siftwake;

/// <summary>
/// A search index in a folder of its own. It keeps the documents too: a search
/// answers with their IDs and <see cref="Get"/> reads one back.
/// </summary>
/// <remarks>
/// Every method may be called from any thread, and searches go on during writes.
/// When a write returns it is on the disk, whole or not at all. One process opens
/// a folder at a time: keep one instance for the life of the program and dispose
/// it at the end.
/// </remarks>
public sealed unsafe class SiftwakeIndex : IDisposable
{
    private const int DamagedIdLimit = 10_000;
    private readonly ulong handle;
    private readonly AutoResetEvent wake = new(false);
    private readonly Thread? maintenance;
    private int disposed;

    private SiftwakeIndex(ulong handle, bool background)
    {
        this.handle = handle;
        if (!background)
            return;
        maintenance = new Thread(MaintenanceLoop) { IsBackground = true, Name = "siftwake-maintenance" };
        maintenance.Start();
    }

    /// <summary>
    /// Damage found or repaired. Raised on the maintenance thread, or by
    /// <see cref="Tick"/> and <see cref="Maintain"/> on yours.
    /// </summary>
    public event Action<IndexWarning>? Warning;

    /// <summary>
    /// Why background maintenance stopped; null while it runs. Close the index
    /// and open it again.
    /// </summary>
    public SiftwakeException? MaintenanceError { get; private set; }

    /// <summary>Version of the native engine.</summary>
    public static string EngineVersion
    {
        get
        {
            Native.Load();
            var bytes = stackalloc byte[64];
            uint length;
            Native.Check(0, Native.sw_engine_version(bytes, 64, &length));
            return Native.Utf8.GetString(bytes, (int)length);
        }
    }

    /// <summary>Opens the index in <paramref name="folder"/>, or makes a new one there.</summary>
    /// <exception cref="SiftwakeException">
    /// <see cref="SiftwakeStatus.Locked"/>: it is open elsewhere.
    /// <see cref="SiftwakeStatus.RebuildRequired"/>: it is damaged.
    /// </exception>
    public static SiftwakeIndex Open(string folder, IndexOptions? options = null)
    {
        options ??= new();
        Native.Load();
        var path = FolderBytes(folder, nameof(folder));
        var native = new Native.OpenOptions
        {
            StructSize = (uint)sizeof(Native.OpenOptions),
            Flags = (options.DirectCommits ? 1u : 0) | (options.StoreTitles ? 2u : 0) | (options.LargeMerges ? 0 : 4u),
        };
        ulong handle;
        fixed (byte* p = path)
            Native.Check(0, Native.sw_content_open_with(p, (uint)path.Length, &native, &handle));
        return new SiftwakeIndex(handle, options.BackgroundMaintenance);
    }

    /// <summary>Writes or replaces one document. Many at once are much faster in <see cref="Upsert(IEnumerable{Document})"/>.</summary>
    public void Upsert(ulong id, string text, string title = "", long modified = 0, ulong size = 0)
    {
        ArgumentNullException.ThrowIfNull(text);
        ArgumentNullException.ThrowIfNull(title);
        var titleBytes = Native.Utf8.GetBytes(title);
        var textBytes = Native.Utf8.GetBytes(text);
        fixed (byte* t = titleBytes, x = textBytes)
            Check(Native.sw_content_upsert(handle, id, t, (uint)titleBytes.Length, modified, size, x, (uint)textBytes.Length));
        wake.Set();
    }

    /// <summary>
    /// Writes or replaces all <paramref name="documents"/> in one step: after a
    /// power cut either all are there or none. An ID may come only once.
    /// </summary>
    /// <remarks>The batch is held in memory and may have up to 2 GB; 1,000 to 10,000 documents at a time are a good size.</remarks>
    /// <returns>How many documents were written.</returns>
    public int Upsert(IEnumerable<Document> documents)
    {
        ArgumentNullException.ThrowIfNull(documents);
        ObjectDisposedException.ThrowIf(disposed != 0, this);
        var packet = new ArrayBufferWriter<byte>(64 * 1024);
        BinaryPrimitives.WriteUInt32LittleEndian(packet.GetSpan(4), 0);
        packet.Advance(4);
        var count = 0;
        foreach (var document in documents)
        {
            var (title, text) = (document.Title ?? "", document.Text ?? throw new ArgumentException($"Document {document.Id} has no text.", nameof(documents)));
            var titleLength = Native.Utf8.GetByteCount(title);
            var textLength = Native.Utf8.GetByteCount(text);
            var need = 32L + titleLength + textLength;
            if (packet.WrittenCount + need > Array.MaxLength)
                throw new ArgumentException("The batch is larger than 2 GB. Write it in several.", nameof(documents));
            var entry = packet.GetSpan((int)need);
            BinaryPrimitives.WriteUInt64LittleEndian(entry, document.Id);
            BinaryPrimitives.WriteInt64LittleEndian(entry[8..], document.Modified);
            BinaryPrimitives.WriteUInt64LittleEndian(entry[16..], document.Size);
            BinaryPrimitives.WriteUInt32LittleEndian(entry[24..], (uint)titleLength);
            BinaryPrimitives.WriteUInt32LittleEndian(entry[28..], (uint)textLength);
            Native.Utf8.GetBytes(title, entry[32..]);
            Native.Utf8.GetBytes(text, entry[(32 + titleLength)..]);
            packet.Advance((int)need);
            count++;
        }
        if (count == 0)
            return 0;
        uint applied;
        fixed (byte* p = packet.WrittenSpan)
        {
            BinaryPrimitives.WriteUInt32LittleEndian(new Span<byte>(p, 4), (uint)count);
            Check(Native.sw_content_upsert_batch(handle, p, (uint)packet.WrittenCount, &applied));
        }
        wake.Set();
        return (int)applied;
    }

    /// <summary>Removes a document. Nothing happens when there is none.</summary>
    public void Remove(ulong id)
    {
        Check(Native.sw_content_remove(handle, id));
        wake.Set();
    }

    /// <summary>Removes documents in one step.</summary>
    public void Remove(IEnumerable<ulong> ids)
    {
        ArgumentNullException.ThrowIfNull(ids);
        ObjectDisposedException.ThrowIf(disposed != 0, this);
        var array = ids.ToArray();
        if (array.Length == 0)
            return;
        fixed (ulong* p = array)
            Check(Native.sw_content_remove_batch(handle, p, (uint)array.Length));
        wake.Set();
    }

    /// <summary>Finds the documents that contain every term of <paramref name="query"/> (separated by spaces).</summary>
    /// <exception cref="TimeoutException"><see cref="SearchOptions.Timeout"/> has passed.</exception>
    public SearchResult Search(string query, SearchOptions? options = null)
    {
        ArgumentNullException.ThrowIfNull(query);
        options ??= new();
        if (options.Limit is < 1 or > 200)
            throw new ArgumentOutOfRangeException(nameof(options), options.Limit, "Limit is 1 to 200.");
        var flags = options.Match switch
        {
            Match.Prefix => 2u,
            Match.Word => 4u,
            Match.Substring => 0u,
            _ => throw new ArgumentOutOfRangeException(nameof(options), options.Match, "Unknown match."),
        } | options.Order switch
        {
            Order.Relevance => 32u,
            Order.NewestFirst => 8u,
            Order.OldestFirst => 16u,
            Order.Id => 0u,
            _ => throw new ArgumentOutOfRangeException(nameof(options), options.Order, "Unknown order."),
        };
        uint timeout = 0;
        if (options.Timeout is { } limit)
        {
            if (limit <= TimeSpan.Zero || limit.TotalMilliseconds > uint.MaxValue)
                throw new ArgumentOutOfRangeException(nameof(options), limit, "Timeout is not in range.");
            timeout = Math.Max(1, (uint)limit.TotalMilliseconds);
        }
        var native = new Native.SearchOptions
        {
            StructSize = (uint)sizeof(Native.SearchOptions),
            Flags = flags,
            Max = (uint)options.Limit,
            TimeoutMs = timeout,
            MinModified = options.MinModified ?? long.MinValue,
            MaxModified = options.MaxModified ?? long.MaxValue,
            MinSize = options.MinSize ?? 0,
            MaxSize = options.MaxSize ?? ulong.MaxValue,
        };
        if (options.MinModified is not null || options.MaxModified is not null)
            native.Filters |= 1;
        if (options.MinSize is not null || options.MaxSize is not null)
            native.Filters |= 2;
        if (native.MinModified > native.MaxModified)
            throw new ArgumentOutOfRangeException(nameof(options), options.MinModified, "MinModified is above MaxModified.");
        if (native.MinSize > Math.Min(native.MaxSize, long.MaxValue))
            throw new ArgumentOutOfRangeException(nameof(options), options.MinSize, "MinSize is above MaxSize or long.MaxValue.");
        var bytes = Native.Utf8.GetBytes(query);
        var hits = stackalloc Native.Hit[options.Limit];
        uint count, total, kind;
        int status;
        fixed (byte* p = bytes)
            status = Native.sw_content_search_with(handle, p, (uint)bytes.Length, &native, hits, (uint)options.Limit, &count, &total, &kind);
        if (status == (int)SiftwakeStatus.Cancelled && disposed == 0)
            throw new TimeoutException($"The search took longer than {options.Timeout}.");
        Check(status);
        var ids = new ulong[count];
        for (var i = 0; i < ids.Length; i++)
            ids[i] = hits[i].Id;
        return new SearchResult(ids, total, kind == 0);
    }

    /// <summary>Reads a document back as it was written; null when there is none.</summary>
    /// <exception cref="SiftwakeException"><see cref="SiftwakeStatus.DataDamaged"/>: this document is damaged, write it again.</exception>
    public Document? Get(ulong id)
    {
        var buffer = ArrayPool<byte>.Shared.Rent(16 * 1024);
        try
        {
            while (true)
            {
                long modified;
                ulong size;
                uint titleLength, textLength;
                int status;
                fixed (byte* p = buffer)
                    status = Native.sw_content_get(handle, id, &modified, &size, p, (uint)buffer.Length, &titleLength, &textLength);
                if (status == (int)SiftwakeStatus.NotFound)
                    return null;
                if (status == (int)SiftwakeStatus.BufferTooSmall)
                {
                    // Another thread may replace it with a longer one before the next call.
                    ArrayPool<byte>.Shared.Return(buffer);
                    buffer = [];
                    buffer = ArrayPool<byte>.Shared.Rent((int)(titleLength + textLength));
                    continue;
                }
                Check(status);
                return new Document(id,
                    Native.Utf8.GetString(buffer, (int)titleLength, (int)textLength),
                    Native.Utf8.GetString(buffer, 0, (int)titleLength), modified, size);
            }
        }
        finally
        {
            ArrayPool<byte>.Shared.Return(buffer);
        }
    }

    /// <summary>The numbers stored with a document, without reading its text; null when there is none.</summary>
    public DocumentInfo? GetInfo(ulong id)
    {
        long modified;
        ulong size;
        var status = Native.sw_content_doc_stat(handle, id, &modified, &size);
        if (status == (int)SiftwakeStatus.NotFound)
            return null;
        Check(status);
        return new DocumentInfo(modified, size);
    }

    /// <summary>Every document ID in the index.</summary>
    public ulong[] GetIds() => ReadIds((buffer, capacity, length) => Native.sw_content_list_doc_ids(handle, buffer, capacity, length));

    /// <summary>
    /// Moves the small writes out of the log into index files. Not needed for
    /// safety: a write is on the disk when it returns.
    /// </summary>
    public void Flush()
    {
        Check(Native.sw_content_flush(handle));
        wake.Set();
    }

    /// <summary>One step of maintenance, for about <paramref name="budget"/>.</summary>
    public MaintenanceState Tick(TimeSpan budget)
    {
        var milliseconds = budget.TotalMilliseconds;
        if (milliseconds is < 0 or > uint.MaxValue)
            throw new ArgumentOutOfRangeException(nameof(budget));
        uint state;
        Check(Native.sw_content_tick(handle, (uint)milliseconds, &state));
        RaiseWarnings();
        return (MaintenanceState)state;
    }

    /// <summary>Does maintenance until nothing is left, for example after a large load.</summary>
    public void Maintain(CancellationToken cancellation = default)
    {
        while (true)
        {
            cancellation.ThrowIfCancellationRequested();
            switch (Tick(TimeSpan.FromMilliseconds(20)))
            {
                case MaintenanceState.Idle:
                    return;
                case MaintenanceState.Pending:
                    cancellation.WaitHandle.WaitOne(5);
                    break;
            }
        }
    }

    /// <summary>
    /// Asks maintenance to merge all files into as few as possible, which makes
    /// searches faster. It needs free disk space for a second copy. Returns at once.
    /// </summary>
    public void MergeAll()
    {
        Check(Native.sw_content_merge_all(handle));
        wake.Set();
    }

    /// <summary>
    /// Copies the index to <paramref name="folder"/>, a missing or empty one.
    /// Returns when done; searches and writes on other threads go on.
    /// </summary>
    public BackupReport Backup(string folder)
    {
        var path = FolderBytes(folder, nameof(folder));
        var report = new Native.BackupReport { StructSize = (uint)sizeof(Native.BackupReport) };
        fixed (byte* p = path)
            Check(Native.sw_content_backup(handle, p, (uint)path.Length, &report));
        return new BackupReport((long)report.Documents, report.Sequence, (long)report.Bytes);
    }

    /// <summary>
    /// Writes the sound documents of a damaged, closed index to a new folder.
    /// The damaged one is not changed.
    /// </summary>
    public static RecoveryReport Recover(string damagedFolder, string newFolder)
    {
        Native.Load();
        var (from, to) = (FolderBytes(damagedFolder, nameof(damagedFolder)), FolderBytes(newFolder, nameof(newFolder)));
        var report = new Native.RecoverReport { StructSize = (uint)sizeof(Native.RecoverReport) };
        var lost = new ulong[DamagedIdLimit];
        uint count;
        fixed (byte* f = from, t = to)
        fixed (ulong* l = lost)
            Native.Check(0, Native.sw_content_recover(f, (uint)from.Length, t, (uint)to.Length, &report, l, (uint)lost.Length, &count));
        return new RecoveryReport((long)report.Documents, (long)report.LostDocuments, lost[..(int)Math.Min(count, (uint)lost.Length)],
            (long)report.Bytes, report.PublicationLost != 0 || report.UnnamedDamage != 0);
    }

    /// <summary>Starts to read every document and index on the disk for damage. Maintenance does the work.</summary>
    public void StartCheck()
    {
        Check(Native.sw_content_check_start(handle));
        wake.Set();
    }

    /// <summary>Stops a running check and forgets what it found. A finished one stays.</summary>
    public void CancelCheck() => Check(Native.sw_content_check_cancel(handle));

    /// <summary>The state of the last check; null when none was started.</summary>
    public CheckReport? GetCheck()
    {
        var status = new Native.CheckStatus { StructSize = (uint)sizeof(Native.CheckStatus) };
        Check(Native.sw_content_check_status(handle, &status));
        if (status.State == 0)
            return null;
        return new CheckReport
        {
            Running = status.State == 1,
            Finished = status.State == 2,
            CheckedBytes = (long)status.CheckedBytes,
            TotalBytes = (long)status.TotalBytes,
            DamagedDocuments = (long)status.DamagedDocuments,
            DamagedOldVersions = (long)status.DamagedOldVersions,
            DamagedSources = (int)status.DamagedSources,
            DamagedIndexes = (int)status.DamagedIndexes,
            DamagedIds = ReadIds((buffer, capacity, length) => Native.sw_content_check_damaged(handle, buffer, capacity, length)),
        };
    }

    /// <summary>Figures of the index.</summary>
    /// <param name="withBytes">Also the byte figures, which reads every document's length.</param>
    public IndexStats GetStats(bool withBytes = false)
    {
        var s = new Native.Stats { StructSize = (uint)sizeof(Native.Stats) };
        Check(withBytes ? Native.sw_content_stats_detailed(handle, &s) : Native.sw_content_stats(handle, &s));
        return new IndexStats
        {
            Documents = (long)s.DocumentCount,
            Sequence = s.Sequence,
            Files = (long)s.RunCount,
            LogBytes = (long)s.ActiveWalBytes,
            DamagedIndexes = (int)s.DamagedIndexRuns,
            DiskBytes = (s.ValidMask & (1 << 5)) != 0 ? (long)s.RetainedBytes : null,
            DocumentBytes = (s.ValidMask & (1 << 6)) != 0 ? (long)s.LivePayloadBytes : null,
        };
    }

    /// <summary>Gives up running searches and closes the index.</summary>
    public void Dispose()
    {
        if (Interlocked.Exchange(ref disposed, 1) != 0)
            return;
        Native.sw_content_close(handle);
        wake.Set();
        if (maintenance is not null && maintenance != Thread.CurrentThread)
            maintenance.Join();
    }

    private void MaintenanceLoop()
    {
        var sinceTick = Stopwatch.StartNew();
        var wait = 0;
        while (true)
        {
            var woken = wake.WaitOne(wait);
            if (disposed != 0)
                return;
            try
            {
                if (wait >= 1000 && !woken && !RaiseWarnings() && sinceTick.ElapsedMilliseconds < 10_000)
                    continue;
                wait = Tick(TimeSpan.FromMilliseconds(20)) switch
                {
                    MaintenanceState.Progressed => 1,
                    MaintenanceState.Pending => 20,
                    _ => 2000,
                };
                sinceTick.Restart();
            }
            catch (ObjectDisposedException)
            {
                return;
            }
            catch (SiftwakeException e) when (e.Status is SiftwakeStatus.IoError or SiftwakeStatus.LimitExceeded or SiftwakeStatus.DataDamaged)
            {
                // A full disk, for example: the index goes on, so does this.
                if (WaitAfterError())
                    return;
            }
            catch (SiftwakeException e)
            {
                MaintenanceError = e;
                return;
            }
        }
    }

    /// <summary>Five seconds without a tick, however many writes come. True when closed.</summary>
    private bool WaitAfterError()
    {
        var clock = Stopwatch.StartNew();
        while (disposed == 0 && clock.ElapsedMilliseconds < 5000)
            wake.WaitOne((int)Math.Max(1, 5000 - clock.ElapsedMilliseconds));
        return disposed != 0;
    }

    /// <summary>True when there was one. They stay queued while nobody listens.</summary>
    private bool RaiseWarnings()
    {
        var any = false;
        while (Warning is { } listeners)
        {
            uint code, length;
            var status = Native.sw_content_next_warning(handle, &code, null, 0, &length);
            if (status == 0 && code == 0)
                break;
            if (status != (int)SiftwakeStatus.BufferTooSmall)
                Check(status);
            var bytes = new byte[Math.Max(length, 1024)];
            fixed (byte* p = bytes)
                status = Native.sw_content_next_warning(handle, &code, p, (uint)bytes.Length, &length);
            if (status == (int)SiftwakeStatus.BufferTooSmall)
                continue;
            Check(status);
            if (code == 0)
                break;
            any = true;
            listeners(new IndexWarning((WarningKind)code, Native.Utf8.GetString(bytes, 0, (int)length)));
        }
        return any;
    }

    private delegate int IdReader(ulong* buffer, uint capacity, uint* length);

    /// <summary>Other threads may add documents between the two calls.</summary>
    private ulong[] ReadIds(IdReader read)
    {
        uint length = 0;
        var ids = Array.Empty<ulong>();
        while (true)
        {
            int status;
            fixed (ulong* p = ids)
                status = read(p, (uint)ids.Length, &length);
            if (status != (int)SiftwakeStatus.BufferTooSmall)
            {
                Check(status);
                return length == ids.Length ? ids : ids[..(int)length];
            }
            ids = new ulong[length + length / 16];
        }
    }

    private void Check(int status)
    {
        if (status == 0)
            return;
        ObjectDisposedException.ThrowIf(disposed != 0, this);
        throw Native.Error(handle, status);
    }

    private static byte[] FolderBytes(string folder, string name)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(folder, name);
        return Native.Utf8.GetBytes(Path.GetFullPath(folder));
    }
}
