# Siftwake Content C ABI v11

The Windows x64 DLL exposes the embedded Siftwake content index to C and .NET
P/Invoke. See the [C header](include/siftwake_capi.h) for types, status values
and buffer ownership.

`sw_abi_version` covers the function signatures, not the on-disk format.
Version 11 added `sw_content_search_with`: searches limited to a range of
`mtime` or `size` ([below](#filters)). Version 10 added `sw_content_get`, which reads a document back
([below](#writes-and-search)). Version 9 added `SW_OPEN_NO_LARGE_MERGES`: ticks now merge full files by themselves
([below](#merge-everything)). Version 8 added `sw_content_merge_all` ([below](#merge-everything)). Version 7 added
relevance order (`SW_ORDER_RELEVANCE`) and `sw_content_open_with` with its flags. Version 6 changed what `sw_content_search` does when it meets a damaged
document: it leaves the document out and queues `SW_WARNING_DOCUMENT_SKIPPED`
([below](#full-check)) instead of failing with `SW_DATA_DAMAGED`. Version 5 added a full check of the documents and indexes on disk
(`sw_content_check_*`, see [Full check](#full-check)), backups and recovery
([below](#backup-and-recovery)), and `SW_DATA_DAMAGED` for a damaged document,
which used to be `SW_REBUILD_REQUIRED` and closed the session. Version 4 added host
warnings for a damaged search index
(`sw_content_next_warning`, stats field `damaged_index_runs`, see
[Damaged search index](#damaged-search-index)). Version 3 added the storage
format calls below. Earlier calls are unchanged.

## Storage format

`sw_format_version` returns the storage format this DLL writes. It reads
every earlier format.

| Format | Written by | Note |
| --- | --- | --- |
| 1 | up to 0.3.1 | |
| 2 | 0.3.2 on | `sw_tick` maintenance rewrites runs with a payload dictionary, which 0.3.1 cannot read |
| 3 | 0.4.1 on | Documents are stored in a shorter form, in files that end in `.swdb` (before: `.fdb`; these are still read). Opening a folder of an earlier release for writing moves it to this format, and 0.4.0 then refuses it as too new |

`sw_content_probe_format` reads the format of an index folder without
opening or locking it, so it also works while another session holds the
folder open. It returns 0 for a folder without an index yet and
`SW_NOT_FOUND` for a missing folder. Before opening with a DLL:

- probe above `sw_format_version`: do not open, ask for a newer DLL;
- probe below it: opening is fine, but it upgrades the folder for good. Back up the whole folder first if an older DLL must keep reading it
  ([details](../docs/RELEASE-0.3.2.md#compatibility)).

From this version on, a newer format also raises the manifest version, so
open and probe return `SW_FORMAT_TOO_NEW` for it and change nothing. Never
rebuild on `SW_FORMAT_TOO_NEW`. DLLs before 0.3.3 cannot tell: they return
`SW_REBUILD_REQUIRED` for a 0.3.2 folder (a 0.3.1 DLL), so a host that
rebuilds on that status should probe with a newer DLL first.

## Build

From the workspace root in Windows PowerShell:

```powershell
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --locked --release --target x86_64-pc-windows-msvc -p siftwake-capi
```

The DLL is `target/x86_64-pc-windows-msvc/release/siftwake_capi.dll`.
The workspace release profile supplies ThinLTO and one codegen unit.
Build with the default unwind panic strategy.

## Index lifecycle

Use a dedicated index directory. Open checks the engine sources strictly and
checks a small content-profile marker. The engine source, WAL, manifest and
index formats are shared with the Rust engine. An existing populated engine
directory without the corresponding marker must be rebuilt by the caller.
The ABI returns `SW_REBUILD_REQUIRED` for an incompatible profile or corrupt
source, and `SW_FORMAT_TOO_NEW` for a folder a newer library wrote. A session that encounters corruption or a panic must be closed.
On `SW_POISONED`, close and try strict reopen before deciding to rebuild.
`SW_IO_ERROR` (a full disk, a failed read) says nothing about the index: do
not rebuild. A refused write was not applied and the session keeps answering
searches; repeat the write once the disk works again. If the next call returns
`SW_POISONED`, the last step of a publication failed and only a reopen can tell
whether that write is there. A call may also report the error of background
work once.
The caller owns any rebuild or directory removal.

Handles are opaque integers. Writes, flush, tick and stats serialize per
handle. Read operations acquire and release their own snapshots without
taking the writer mutex. Close cancels in-flight queries, waits for active
operations and engine workers, then releases the index lock. Leave DLL
unloading to the hosting process lifecycle.

`sw_content_last_error` reads the latest error message for that handle on
the calling thread. Use handle zero for open, probe and engine-version
failures.
Error strings are diagnostic UTF-8. Use the numeric status for control flow.

## Writes and search

A document uses scope `frunner`, collection `files` and a lowercase,
16-digit hex encoding of its unsigned document ID. The path stays with the
caller. Each document stores both 64-bit metadata fields. The supplied
title is checked as UTF-8 and stored only by a session opened with
`SW_OPEN_STORE_TITLES`; otherwise the stored title is empty.

`sw_content_open_with` takes these flags (ABI version 7); they hold for that
session only:

| Flag | Effect |
| --- | --- |
| `SW_OPEN_STORE_TITLES` | Titles are stored and searched like the text. `SW_CONTENT_ONLY` then returns `SW_INVALID_ARG` |
| `SW_OPEN_NO_LARGE_MERGES` | Ticks do not merge full files into larger ones by themselves (ABI version 9; [below](#merge-everything)) |

Small commits go to one synced log and are indexed later. `SW_OPEN_DIRECT_COMMITS`
(bit 1), which turned that off, was removed in ABI version 11 and is refused.

`upsert_batch` is a single streamed atomic commit. The little-endian packet
starts with a `u32 count`. For each of its entries (one or more) write
`[u64 doc_id][i64 mtime][u64 size][u32 title_len][u32 text_len][title][text]`.
Lengths are UTF-8 bytes. Title and text of one document together are at
most 32 MiB minus 4 KiB (the engine limit with room for the key and
fields); a larger one returns `SW_LIMIT_EXCEEDED` and nothing of the batch
is written.
There is no limit on the entries of a batch: past 10,000 documents or 64 MiB
the engine writes several files and publishes them at once. Duplicate IDs, count
mismatches and trailing bytes fail the batch. An error raised while a record
is being parsed includes the zero-based record index in the error message.
A successful remove is idempotent for an absent document.

The DLL does not copy the text: the engine writes it to its staging file
straight from the caller's packet (`upsert_batch`) or buffer (`upsert`), and keeps
neither past the call. A document above 256 KiB is staged, indexed and copied
into its run in pieces, so committing a 32 MiB document costs about 19 MiB of
private commit on top of the caller's packet at 50k documents (index and word
work, not a second copy of the text; it was 65 MiB in 0.3.1).
`doc_stat` reads a document's fields only, never its whole text.

`sw_content_get` (ABI version 10) reads a document back: title and text exactly
as they were written, one after the other in the caller's buffer, and both
metadata fields. On `SW_BUFFER_TOO_SMALL` it sets both lengths; each call reads
the document again, so start with a buffer that fits most of yours. It sees
every finished write and does not wait for a running one. A document written
without `SW_OPEN_STORE_TITLES` has an empty title.

Search verifies an AND of space-separated terms with Turkish folding. The
`flags` argument selects how terms match and the order of hits (added in
ABI version 2):

| Flag | Effect |
| --- | --- |
| none | Substring matching, hits in ascending document ID order |
| `SW_MATCH_PREFIX` | A term matches the start of a word: `kitap` finds *kitaplarımızdan* |
| `SW_MATCH_WORD` | A term matches a whole word |
| `SW_ORDER_MTIME_DESC` | Newest `mtime` first, ties by document ID |
| `SW_ORDER_MTIME_ASC` | Oldest `mtime` first, ties by document ID |
| `SW_ORDER_RELEVANCE` | Best matches first, ties by document ID (ABI version 7) |
| `SW_CONTENT_ONLY` | Accepted without stored titles, where search covers the text only |

One matching flag and one order flag may be combined. Two matching flags, two
order flags or an unknown bit return `SW_INVALID_ARG`. By relevance, rare
terms, frequent use in a document, short documents and titles count more, and
a whole word counts more than a part of one; `score` in the hits stays 0.
Titles count only where they are stored (`SW_OPEN_STORE_TITLES`). A word is a run of letters and
digits in the folded text. Substring terms shorter than three Unicode scalar
values fail with `SW_TERM_TOO_SHORT`; word and prefix terms may be shorter.
Word and prefix terms are answered from per-run word dictionaries; substring
terms from gram files that maintenance (`tick`) builds, and by scanning the
documents of runs that have none yet. The mtime order comes from per-run
order caches, also built by maintenance; runs without one are ranked by
reading their documents' fields. The page is the first `max` hits of that
order.

Passing max zero selects 50. Explicit max values are 1–200. Provide a hit
buffer of at least max elements. On `SW_BUFFER_TOO_SMALL`, `out_count`
contains that capacity. Hits carry score 0 and position `UINT32_MAX`.
`AtLeast` is a verified lower bound. A timeout or close cancels cooperatively and discards partial
search output. Blocked OS I/O can delay cancellation.

### Filters

`sw_content_search_with` (ABI version 11) takes a `sw_search_options_v1`
instead of the three numbers, and can limit the search to documents whose
`mtime` and `size` lie in a range, both ends included:

```c
sw_search_options_v1 o = {0};
o.struct_size = sizeof o;
o.flags = SW_MATCH_PREFIX | SW_ORDER_RELEVANCE;
o.filters = SW_FILTER_MTIME | SW_FILTER_SIZE;
o.min_mtime = last_week; o.max_mtime = INT64_MAX;
o.min_size = 1 << 20;    o.max_size = UINT64_MAX;
```

Without its bit in `filters` a range is not read. An unknown bit, a minimum
above its maximum and a `min_size` above `INT64_MAX` return `SW_INVALID_ARG`;
a document whose size is above `INT64_MAX` is in no size range. The query must
still have a term. Where ticks have built the mtime order cache, an `mtime`
range reads its values from there; a `size` range reads the documents or their
index.

### Document IDs

For `list_doc_ids`, probe with capacity zero and retry using `out_len`.
The two calls may see different snapshots during writes, in which case retry
on `SW_BUFFER_TOO_SMALL`. The cursor scans visible keys and tombstones
without decoding document bodies.

## Maintenance and stats

Call `tick` between batches or on an idle writer loop. A zero budget only
checks whether there is work. A positive budget lets one maintenance step
advance. `PENDING` includes unfinished work, gram files and order caches not
yet built for a run, and files waiting for an existing snapshot pin. Tick until
`IDLE` after a load: at 50k, substring search over runs without gram files
was ~40× slower and mtime order ~10× slower. The budget is soft once filesystem I/O or publication begins.

### Damaged search index

Word dictionaries, gram files and order caches are derived files: a damaged
one never makes a result wrong and never returns `SW_REBUILD_REQUIRED`.
Searches of that run scan its documents instead, which at 50k took
0.2–0.7 s per query instead of a few milliseconds, until maintenance rebuilds
the file. Tick checks the caches present at open in the background
(`PENDING` until done) and rebuilds damaged ones before new merges; a search
that runs into damage first marks it the same way.

The host is told (ABI version 4):

- `sw_content_next_warning` returns `SW_WARNING_INDEX_DAMAGED` once when a
  damaged index is found (by a search, a tick or the open, whose finding the
  first search or tick reports), and
  `SW_WARNING_INDEX_REPAIRED` once the tick has rebuilt every damaged index.
  Each comes with an English message for logs or a status line. Poll it after
  searches and ticks; `SW_WARNING_NONE` means nothing new.
- Stats field `damaged_index_runs` (`SW_STAT_DAMAGED_INDEX_RUNS`) counts the
  runs still waiting for the rebuild.

Keep ticking while it is nonzero: the rebuild runs on tick.

### Merge everything

Maintenance keeps a large index in several files, so that old documents are not
rewritten again and again. Each search visits all of them. Once eight full files
(about 100,000 documents or 64 MiB each) have come together, ticks merge them into
one of up to about a million documents, beside searches and writes. That writes
each document about once more and needs free space for a second copy of those
files; without the space they stay as they are. `SW_OPEN_NO_LARGE_MERGES` turns it
off. A few files always remain. `sw_content_merge_all` merges them into one, or into one for
every million documents or GiB of stored text:

1. Call it after a large load, or from time to time. It returns at once.
2. Keep ticking until `SW_IDLE`. Searches and writes go on.

It rewrites the files it merges and needs free space for a second copy until it
is done. Later writes go to new small files again. Once
a fifth of a large merged file is replaced or removed documents, ticks rewrite it
(not with `SW_OPEN_NO_LARGE_MERGES`: then the next call does). A close gives the
step under way up; nothing is lost.

### Full check

A normal open trusts the files, and a document is checked when it is read. A
damaged document nobody reads stays unnoticed, so a host can ask for a check:

1. `sw_content_check_start` returns at once. It never starts by itself.
2. Keep ticking. Each tick reads about 4 MiB, before it starts new merges;
   searches and writes go on. `sw_content_check_status` shows the progress.
3. If the check found something, `SW_WARNING_CHECK_FOUND_DAMAGE` is queued once.
   `sw_content_check_damaged` lists the damaged documents.

| Finding | Meaning | What to do |
| --- | --- | --- |
| `damaged_documents` | Their stored text is damaged | Upsert them again, or remove them |
| `damaged_old_versions` | Damaged, but already replaced or removed | Nothing is lost; a recovery drops them |
| `damaged_indexes` | A derived index is damaged | Close and open: the open rebuilds it |
| `damaged_sources` without damaged documents | Damage between the documents | Recover to a new folder |

Findings never fail the session. A call for one damaged document, or a backup,
returns `SW_DATA_DAMAGED`; the session goes on. A search leaves out the damaged
documents found so far, from its hits and its total, and searches all others;
`SW_WARNING_DOCUMENT_SKIPPED` says how many, and again when there are more.
A search that never reads a document's text can still return the ID of a
damaged one that nothing has read yet. A device error (`SW_IO_ERROR`) still fails the
search: the bytes may be readable the next time. Maintenance leaves a damaged source file
as it is and queues `SW_WARNING_MAINTENANCE_LIMITED` once: space in it is not
reclaimed until a recovery. Files the system
holds in memory are checked as it returns them: damage below its cache can
show up only after a restart.

### Backup and recovery

`sw_content_backup` copies the index to a new folder while it is in use. Call it
on a thread of its own. The copy holds the documents and the main index; the
other search caches are built by ticks after its first open. The tick that finds
nothing left to do also writes the small file that makes the next open fast.

`sw_content_recover` writes the sound documents of a damaged, closed index to a
new folder and lists the IDs it could not save. The damaged folder is not
changed. Damaged documents never come back as an older version unless
`unnamed_damage` or `publication_lost` is set; then compare the new index with
your own data.

### Stats

Initialize `struct_size` before each stats call. Fields with a cleared
`valid_mask` bit are absent. Cheap stats provide the publication counters,
active WAL length and current maintenance flags. Detailed stats additionally
scan visible payload lengths and engine-owned file sizes. A changing file
inventory can invalidate byte fields. Retained bytes include owned scratch
files while present. Live disk includes manifest-selected file families and
their internal dead records. Pinned retired bytes count files retained by
snapshots. These are logical byte counts.
