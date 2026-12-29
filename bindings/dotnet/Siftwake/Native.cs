using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text;

[assembly: DisableRuntimeMarshalling]

namespace Siftwake;

/// <summary>The C interface, capi/include/siftwake_capi.h.</summary>
internal static unsafe partial class Native
{
    private const string Library = "siftwake_capi";
    internal const uint AbiVersion = 11;

    [StructLayout(LayoutKind.Sequential)]
    internal struct OpenOptions
    {
        public uint StructSize, Flags;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct SearchOptions
    {
        public uint StructSize, Flags, Max, TimeoutMs, Filters, Reserved;
        public long MinModified, MaxModified;
        public ulong MinSize, MaxSize;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct Hit
    {
        public ulong Id;
        public int Score;
        public uint Position;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct Stats
    {
        public uint StructSize, Reserved;
        public ulong ValidMask, DocumentCount, Sequence, Generation, RunCount, ActiveWalBytes;
        public ulong RetainedBytes, LivePayloadBytes, LiveDiskBytes, PinnedRetiredBytes;
        public uint RevisionState, PendingRevisionJobs, CleanupPending, DamagedIndexRuns;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct CheckStatus
    {
        public uint StructSize, State;
        public ulong CheckedBytes, TotalBytes, DamagedDocuments, DamagedOldVersions;
        public uint DamagedSources, DamagedIndexes;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct BackupReport
    {
        public uint StructSize, Reserved;
        public ulong Documents, Sequence, Bytes;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct RecoverReport
    {
        public uint StructSize, PublicationLost;
        public ulong Documents, LostDocuments, Bytes;
        public uint UnnamedDamage, Reserved;
    }

    [LibraryImport(Library)] internal static partial uint sw_abi_version();
    [LibraryImport(Library)] internal static partial uint sw_format_version();
    [LibraryImport(Library)] internal static partial int sw_content_probe_format(byte* dir, uint len, uint* format);
    [LibraryImport(Library)] internal static partial int sw_engine_version(byte* buf, uint cap, uint* len);
    [LibraryImport(Library)] internal static partial int sw_content_open_with(byte* dir, uint len, OpenOptions* options, ulong* handle);
    [LibraryImport(Library)] internal static partial int sw_content_close(ulong h);
    [LibraryImport(Library)] internal static partial int sw_content_upsert(ulong h, ulong id, byte* title, uint titleLen, long mtime, ulong size, byte* text, uint textLen);
    [LibraryImport(Library)] internal static partial int sw_content_upsert_batch(ulong h, byte* bytes, uint len, uint* applied);
    [LibraryImport(Library)] internal static partial int sw_content_remove(ulong h, ulong id);
    [LibraryImport(Library)] internal static partial int sw_content_remove_batch(ulong h, ulong* ids, uint count);
    [LibraryImport(Library)] internal static partial int sw_content_doc_stat(ulong h, ulong id, long* mtime, ulong* size);
    [LibraryImport(Library)] internal static partial int sw_content_get(ulong h, ulong id, long* mtime, ulong* size, byte* buf, uint cap, uint* titleLen, uint* textLen);
    [LibraryImport(Library)] internal static partial int sw_content_list_doc_ids(ulong h, ulong* buf, uint cap, uint* len);
    [LibraryImport(Library)] internal static partial int sw_content_search_with(ulong h, byte* query, uint queryLen, SearchOptions* options, Hit* buf, uint cap, uint* count, uint* total, uint* totalKind);
    [LibraryImport(Library)] internal static partial int sw_content_flush(ulong h);
    [LibraryImport(Library)] internal static partial int sw_content_tick(ulong h, uint budgetMs, uint* state);
    [LibraryImport(Library)] internal static partial int sw_content_backup(ulong h, byte* to, uint len, BackupReport* report);
    [LibraryImport(Library)] internal static partial int sw_content_recover(byte* from, uint fromLen, byte* to, uint toLen, RecoverReport* report, ulong* lost, uint cap, uint* len);
    [LibraryImport(Library)] internal static partial int sw_content_merge_all(ulong h);
    [LibraryImport(Library)] internal static partial int sw_content_check_start(ulong h);
    [LibraryImport(Library)] internal static partial int sw_content_check_cancel(ulong h);
    [LibraryImport(Library)] internal static partial int sw_content_check_status(ulong h, CheckStatus* status);
    [LibraryImport(Library)] internal static partial int sw_content_check_damaged(ulong h, ulong* buf, uint cap, uint* len);
    [LibraryImport(Library)] internal static partial int sw_content_stats(ulong h, Stats* stats);
    [LibraryImport(Library)] internal static partial int sw_content_stats_detailed(ulong h, Stats* stats);
    [LibraryImport(Library)] internal static partial int sw_content_next_warning(ulong h, uint* code, byte* buf, uint cap, uint* len);
    [LibraryImport(Library)] internal static partial int sw_content_last_error(ulong h, byte* buf, uint cap, uint* len);

    /// <summary>Refuses text that is not valid UTF-16 instead of changing it.</summary>
    internal static readonly UTF8Encoding Utf8 = new(false, true);

    private static volatile bool loaded;

    /// <summary>A clear error when the native library is missing or another version.</summary>
    internal static void Load()
    {
        if (loaded)
            return;
        uint version;
        try
        {
            version = sw_abi_version();
        }
        catch (Exception e) when (e is DllNotFoundException or BadImageFormatException)
        {
            throw new PlatformNotSupportedException(
                $"The native library siftwake_capi could not be loaded. This package contains it for Windows x64; the process is {RuntimeInformation.RuntimeIdentifier}.", e);
        }
        if (version != AbiVersion)
            throw new InvalidOperationException(
                $"siftwake_capi has interface version {version}, this package needs {AbiVersion}. Another copy of the library is loaded.");
        loaded = true;
    }

    /// <summary>Call on the thread that got <paramref name="status"/>.</summary>
    internal static SiftwakeException Error(ulong handle, int status)
    {
        var message = "";
        uint length = 0;
        if (sw_content_last_error(handle, null, 0, &length) == (int)SiftwakeStatus.BufferTooSmall && length > 0)
        {
            var bytes = new byte[length];
            fixed (byte* p = bytes)
                if (sw_content_last_error(handle, p, length, &length) == 0)
                    message = Encoding.UTF8.GetString(bytes, 0, (int)length);
        }
        var code = (SiftwakeStatus)status;
        return new SiftwakeException(code, message.Length == 0 ? code.ToString() : $"{code}: {message}");
    }

    internal static void Check(ulong handle, int status)
    {
        if (status != 0)
            throw Error(handle, status);
    }
}
