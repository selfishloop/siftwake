namespace Siftwake;

/// <summary>Why a call failed. The values are those of the C interface.</summary>
public enum SiftwakeStatus
{
    /// <summary>The index is not open.</summary>
    InvalidHandle = -1,
    /// <summary>An argument is out of range, or an ID comes twice in one batch.</summary>
    InvalidArgument = -2,
    /// <summary>Text is not valid UTF-8.</summary>
    InvalidUtf8 = -3,
    /// <summary>A buffer is too small. Handled inside this library.</summary>
    BufferTooSmall = -4,
    /// <summary>A term of a <see cref="Match.Substring"/> search has fewer than three characters.</summary>
    TermTooShort = -5,
    /// <summary>The folder is damaged or holds something else. See <see cref="SiftwakeIndex.Recover"/>.</summary>
    RebuildRequired = -6,
    /// <summary>Not ready.</summary>
    NotReady = -7,
    /// <summary>The document or folder does not exist.</summary>
    NotFound = -8,
    /// <summary>The disk refused: full, or a failed read. The index is not to blame; try again later.</summary>
    IoError = -9,
    /// <summary>The call was given up.</summary>
    Cancelled = -10,
    /// <summary>An internal error. Close the index.</summary>
    Panic = -11,
    /// <summary>The index is being closed.</summary>
    Closed = -12,
    /// <summary>The folder is open in another process or another <see cref="SiftwakeIndex"/>.</summary>
    Locked = -13,
    /// <summary>The last write may or may not be there. Close the index and open it again.</summary>
    Poisoned = -14,
    /// <summary>A document is too large (title and text together: 32 MiB minus 4 KiB).</summary>
    LimitExceeded = -15,
    /// <summary>A newer version wrote the folder. Nothing was changed.</summary>
    FormatTooNew = -16,
    /// <summary>A document does not match its checksum. Everything else goes on.</summary>
    DataDamaged = -17,
}

/// <summary>An error of the engine.</summary>
public sealed class SiftwakeException : Exception
{
    internal SiftwakeException(SiftwakeStatus status, string message) : base(message) => Status = status;

    /// <summary>What went wrong.</summary>
    public SiftwakeStatus Status { get; }
}

/// <summary>How a search term matches.</summary>
public enum Match
{
    /// <summary>The start of a word: <c>kitap</c> finds <i>kitaplarımız</i>.</summary>
    Prefix,
    /// <summary>A whole word.</summary>
    Word,
    /// <summary>Anywhere in a word. Terms need three or more characters.</summary>
    Substring,
}

/// <summary>The order of the hits. Ties are in ascending ID order.</summary>
public enum Order
{
    /// <summary>Best matches first (BM25).</summary>
    Relevance,
    /// <summary>Largest <see cref="Document.Modified"/> first.</summary>
    NewestFirst,
    /// <summary>Smallest <see cref="Document.Modified"/> first.</summary>
    OldestFirst,
    /// <summary>Ascending document ID.</summary>
    Id,
}

/// <summary>Options of <see cref="SiftwakeIndex.Open"/>. They hold until the index is closed.</summary>
public sealed record IndexOptions
{
    /// <summary>
    /// Do maintenance on a thread of its own (default). Without it call
    /// <see cref="SiftwakeIndex.Tick"/> or <see cref="SiftwakeIndex.Maintain"/>:
    /// searches slow down when nobody does.
    /// </summary>
    public bool BackgroundMaintenance { get; init; } = true;

    /// <summary>
    /// Store titles and search them like the text (default). Without it titles
    /// are dropped.
    /// </summary>
    public bool StoreTitles { get; init; } = true;

    /// <summary>
    /// Merge large files by itself (default). It makes searches faster, writes
    /// each document about once more and needs free disk space for a second copy.
    /// </summary>
    public bool LargeMerges { get; init; } = true;

    /// <summary>
    /// Every write makes its own index files before it returns. Off by default:
    /// small writes then go to one log, just as durable and several times faster.
    /// </summary>
    public bool DirectCommits { get; init; }
}

/// <summary>A document, to write or as <see cref="SiftwakeIndex.Get"/> reads it back.</summary>
/// <param name="Id">Your number for it. A document with the same ID is replaced.</param>
/// <param name="Text">The text to search. It is stored as it is.</param>
/// <param name="Title">Counts more than the text in <see cref="Order.Relevance"/>. Empty when it was written without <see cref="IndexOptions.StoreTitles"/>.</param>
/// <param name="Modified">For the time orders, in any unit you like, the same for all documents.</param>
/// <param name="Size">A number of yours, for example the length of the original file.</param>
public readonly record struct Document(ulong Id, string Text, string Title = "", long Modified = 0, ulong Size = 0);

/// <summary>The numbers stored with a document.</summary>
/// <param name="Modified"><see cref="Document.Modified"/>.</param>
/// <param name="Size"><see cref="Document.Size"/>.</param>
public readonly record struct DocumentInfo(long Modified, ulong Size);

/// <summary>Options of a search.</summary>
public sealed record SearchOptions
{
    /// <summary>How terms match.</summary>
    public Match Match { get; init; } = Match.Prefix;

    /// <summary>The order of the hits.</summary>
    public Order Order { get; init; } = Order.Relevance;

    /// <summary>The most hits to return, 1 to 200.</summary>
    public int Limit { get; init; } = 50;

    /// <summary>Only documents whose <see cref="Document.Modified"/> is at least this.</summary>
    public long? MinModified { get; init; }

    /// <summary>Only documents whose <see cref="Document.Modified"/> is at most this.</summary>
    public long? MaxModified { get; init; }

    /// <summary>
    /// Only documents whose <see cref="Document.Size"/> is at least this. With a
    /// size limit, documents above <see cref="long.MaxValue"/> are never found.
    /// </summary>
    public ulong? MinSize { get; init; }

    /// <summary>Only documents whose <see cref="Document.Size"/> is at most this.</summary>
    public ulong? MaxSize { get; init; }

    /// <summary>Give up with a <see cref="TimeoutException"/> after this long. Null: never.</summary>
    public TimeSpan? Timeout { get; init; }
}

/// <summary>The hits of a search.</summary>
/// <param name="Ids">The documents, in the order asked for.</param>
/// <param name="Total">How many documents match, or at least so many.</param>
/// <param name="TotalIsExact">Whether <paramref name="Total"/> is the exact number.</param>
public sealed record SearchResult(IReadOnlyList<ulong> Ids, long Total, bool TotalIsExact);

/// <summary>What a maintenance step did.</summary>
public enum MaintenanceState
{
    /// <summary>Nothing left to do.</summary>
    Idle = 0,
    /// <summary>A step was finished.</summary>
    Progressed = 1,
    /// <summary>Work goes on in the background, or waits for a search to end.</summary>
    Pending = 2,
}

/// <summary>Figures of the index. Byte figures are null unless asked for, and while files change.</summary>
public sealed record IndexStats
{
    /// <summary>Documents in the index.</summary>
    public required long Documents { get; init; }
    /// <summary>Number of the last write.</summary>
    public required ulong Sequence { get; init; }
    /// <summary>Files a search visits.</summary>
    public required long Files { get; init; }
    /// <summary>Bytes of the log that small writes go to.</summary>
    public required long LogBytes { get; init; }
    /// <summary>Files whose search index is damaged and waits for its repair.</summary>
    public required int DamagedIndexes { get; init; }
    /// <summary>Every byte on disk.</summary>
    public long? DiskBytes { get; init; }
    /// <summary>Bytes of the current documents as they are stored.</summary>
    public long? DocumentBytes { get; init; }
}

/// <summary>What a warning is about.</summary>
public enum WarningKind
{
    /// <summary>A search index is damaged. Results stay correct but slower until maintenance repairs it.</summary>
    IndexDamaged = 1,
    /// <summary>Every damaged search index is repaired.</summary>
    IndexRepaired = 2,
    /// <summary>A check found damage, see <see cref="SiftwakeIndex.GetCheck"/>.</summary>
    CheckFoundDamage = 3,
    /// <summary>Maintenance leaves damaged files as they are.</summary>
    MaintenanceLimited = 4,
    /// <summary>Damaged documents are left out of searches. Write them again.</summary>
    DocumentSkipped = 5,
}

/// <summary>A message for a log or a status line.</summary>
/// <param name="Kind">What it is about.</param>
/// <param name="Message">In English.</param>
public sealed record IndexWarning(WarningKind Kind, string Message);

/// <summary>The state of a full check.</summary>
public sealed record CheckReport
{
    /// <summary>Whether it is still running. Maintenance does the work.</summary>
    public required bool Running { get; init; }
    /// <summary>Whether it is done.</summary>
    public required bool Finished { get; init; }
    /// <summary>Bytes read so far.</summary>
    public required long CheckedBytes { get; init; }
    /// <summary>Bytes to read.</summary>
    public required long TotalBytes { get; init; }
    /// <summary>Damaged documents. Write them again.</summary>
    public required long DamagedDocuments { get; init; }
    /// <summary>Damaged versions that were already replaced or removed. Nothing is lost.</summary>
    public required long DamagedOldVersions { get; init; }
    /// <summary>Damaged source files. Without damaged documents: <see cref="SiftwakeIndex.Recover"/>.</summary>
    public required int DamagedSources { get; init; }
    /// <summary>Damaged search indexes. The next open repairs them.</summary>
    public required int DamagedIndexes { get; init; }
    /// <summary>IDs of damaged documents, at most 10,000.</summary>
    public required IReadOnlyList<ulong> DamagedIds { get; init; }
}

/// <summary>What a backup holds.</summary>
/// <param name="Documents">Documents in the copy.</param>
/// <param name="Sequence">The write the copy ends with.</param>
/// <param name="Bytes">Its size.</param>
public sealed record BackupReport(long Documents, ulong Sequence, long Bytes);

/// <summary>What a recovery saved.</summary>
/// <param name="Documents">Documents in the new folder.</param>
/// <param name="LostDocuments">Damaged documents that are not in it.</param>
/// <param name="LostIds">Their IDs, at most 10,000.</param>
/// <param name="Bytes">Size of the new folder.</param>
/// <param name="OldVersionsPossible">
/// Damage hid which versions are current: removed or replaced documents can be
/// back and <paramref name="LostIds"/> can be incomplete. Compare with your own data.
/// </param>
public sealed record RecoveryReport(long Documents, long LostDocuments, IReadOnlyList<ulong> LostIds, long Bytes, bool OldVersionsPossible);
