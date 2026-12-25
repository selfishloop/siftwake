# Engine contracts

Siftwake `0.3.6` provides an embedded Rust engine with a single database
owner, versioned documents, consistent snapshots and derived search indexes.

## Data and ordering

`(scope, collection, id)` identifies one visible document. Updates replace
the complete value. Deletes shadow previous revisions. Search results are
ordered lexicographically by the full key, or by an integer field declared in
`Options::sorted_fields` (default `mtime`) with ties by key.

Text terms match as a whole word (`Word`), a word start (`Prefix`, the
default) or anywhere (`Substring`). A word is a run of letters and digits in
the folded text. Terms made only of letters and digits are answered from each
run's word dictionary, written by every commit and merge. Substring terms use
the gram file that maintenance builds over the dictionary's words (without
it, the dictionary's words are scanned). Other terms, such as terms with
punctuation, are verified on the folded title and text of the documents, which
can scan a large part of the document set.

Scalar metadata equality, inclusive `i64` ranges and reverse same-scope links
are supported. Applications choose a consistent numeric representation.
The owned write path is removed; signed-zero metadata has not been re-checked
between the light WAL layer and runs. [Open work](OPEN-WORK.md)

## Source and derived data

The WAL and immutable `.fdb` sources, selected by the `.ready` manifest, define
the committed state. Search index files such as `.idx` are derived caches.
The default `Check::Sealed` open trusts each run's seal and verifies index
blocks and documents when they are read; `Check::Strict` checks authoritative
sources and index relationships before returning. An intact cache cannot
establish the integrity of a damaged source.
`Database::start_check` reads every source and index again while the database
is open and names the damaged documents; maintenance advances it in steps of
about 4 MiB ([report](INTEGRITY-CHECK-20261221.md)).
A document that does not match its checksum is `Error::Damaged`; the handle
stays usable, and maintenance leaves its run alone (`damaged_runs`).
`Snapshot::backup` copies an open database to a new folder, and `recover`
writes the sound documents of a damaged one to a new folder and names the lost
ones ([report](BACKUP-RECOVERY-20261221.md)).

Sources and the WAL use FDBLOG04; new runs store document bodies of
128 B to 256 KiB compressed with LZ4 (OFZ1) when that makes them smaller. New runs write
SEG06 packed postings without text trigrams; SEG05 runs still open. Derived
caches are MET04 record pages, seals (v3), word dictionaries (SWWRD007; older
files are ignored and rebuilt by maintenance), gram files (SWGRM001), mtime
order (SWORD001) and field order (SWSRT001). Hot derived
files are read through read-only mapped views; sources only on Windows. Product version changes are
independent of storage format identifiers.

## Publication and readers

Commits are staged, validated and durably written before successful return.
The files of a commit are synced side by side; the publishing rename waits for
all of them.
The writer publishes the new snapshot view before acknowledging success.
After a power loss an acknowledged transaction is there and one in flight is
there whole or not at all, provided the disk keeps what a completed sync
wrote. This is checked on a model of the file operations
([report](POWER-LOSS-20261219.md)) and by resetting virtual machines by force
while they write ([0.3.4](RELEASE-0.3.4.md#checks)). Neither shows what a
physical disk does with its own cache.
A write refused by a full disk or a device error is not applied, its files are
removed and the handle stays usable; only an error of the publishing rename
itself closes it until a reopen ([report](DISK-FAULTS-20261219.md)). With the
light WAL layer a failed append is taken back; the handle closes only when
that, or the sync of the log, fails.
Readers acquire a committed sequence and pin the associated storage. Background
work builds immutable outputs, and the owner publishes ready work.

One operating-system owner lock protects a database directory. Use snapshot
readers inside that owner process. The local JSON Lines process provides another
application access path.

## Current defaults

| Choice | Current preview |
| --- | --- |
| Build features | none to choose; the engine is one build |
| Search | One `search`; `Sort::Key`, `Count::Fast`, `Match::Prefix` and `Hits::Full` by default (first page, then at most 4 workers) |
| Open | `Check::Sealed` |
| Commit | Streamed path, atomic |
| Sorted fields | `["mtime"]` |
| Derived caches | Built by maintenance in the background |
| WAL sync | Enabled in ordinary builds |
| Light WAL layer | On (`Options::streamed_wal_layer`; C ABI: `SW_OPEN_DIRECT_COMMITS` turns it off): a commit of at most 128 mutations and 8 MiB is one synced log append, readable at once; a background flush writes runs from 256 keys or 8 MiB on |
| Removal of obsolete files | After the commit; on Windows on a background thread, finished before the database closes |
| Revision reclamation | Enabled with background planning and rewrite |
| Maintenance publication | Owner commits or explicit maintenance polling |

## Limits

Every limit below is checked before anything is written. A request beyond a
limit returns `Error::Invalid` and nothing of it is stored: a commit is all
or nothing. Some messages are still generic (for example "first/experimental
query limits"). `commit_chunked` is not atomic;
chunks committed before the failing one stay committed and the error reports
them.

| What | Limit |
| --- | --- |
| **Document (encoded key, title, text, fields, links)** | **32 MiB** (`MAX_DOCUMENT_BYTES`), every path |
| C ABI title + text | 32 MiB minus 4 KiB (room for key and fields) |
| Fields per document | 256; names 1–256 bytes |
| Links per document | 1,024, same scope |
| Key components (`scope`, `collection`, `id`) | 1–1,024 bytes, no control characters |
| Mutations per commit | 1–10,000, one per key |
| Commit (WAL frame) | 64 MiB encoded |
| Commit key bytes | 1 MiB of key strings (about 340 keys at the 3 × 1,024-byte maximum; ordinary keys reach the 10,000-mutation limit first) |
| Commit index estimate | 24 MiB; ordinary documents reach the 10,000-mutation limit first |
| Query text | 4,096 bytes |
| Query `limit` | Key order: 1–1,000. First page (`Count::Fast`, offset 0) and `Sort::Field`: 1–200 |
| `offset + limit` | 4,096 (cancellable and first-page paths) |
| Exact filters / ranges per query | 256 / 32 |
| `Sort::Field` | Fields listed in `Options::sorted_fields`: at most 8, names 1–256 bytes; integer values only; offset 0, `Count::Fast` |
| `Sort::Relevance` | Limit 1–1,000, offset + limit at most 4,096; equal scores in key order |
| Text matching | Terms combined with AND over title and text; `Prefix` (default), `Word` or `Substring`. `Prefix` and `Word` terms of two or more characters come from the word dictionary; one-character terms, and `Substring` terms shorter than 3 characters, are verified document by document (slower) |

**Large documents (above a few MiB).** They are accepted up to the limit,
with these costs (measured at 50k; see
[LARGE-DOCUMENTS-50K-20261124.md](LARGE-DOCUMENTS-50K-20261124.md)):

- Committing one costs about its own size in extra process memory (a
  32 MiB document: 36 MiB beside the caller copy). Building its derived
  caches (word dictionary) costs about three times its size, for the
  duration of that build.
- A search that has to check a large document reads all of it. With 2, 8
  and 32 MiB documents that many queries match first, the 41-query first-page
  p95 sum rose from 156 to 1,330 ms and read memory from 18 to 116 MiB.
- A result page with `Hits::Full` returns whole documents: a page of large
  documents is as large as they are. `Hits::Keys` returns keys and versions
  only and reads no document for the page.

**Compatibility.** Earlier releases read documents up to 2 MiB of title and
text (4 MiB encoded). A database that holds a document encoded above 2 MiB
is published with manifest version 4. Earlier releases refuse to open it;
their message is "corrupt database: invalid manifest active source". The
marker stays once set. Databases without such a document stay at version 3
and remain readable by earlier releases.

## Bounds and lifecycle

Atomic batches are subject to 10,000 mutations, 64 MiB frame capacity, key
allowance and builder admission. Total process RAM also includes caller data,
readers, returned documents, allocator capacity and background work.

Snapshots retain old source files until their pins are released. Retained disk
therefore depends on update history, maintenance progress and reader lifetimes.
Host event loops should provide maintenance polling opportunities.

The process-kill and reopen tests establish recovery for their recorded
interruption points. Power-loss behavior and filesystem durability require
separate evidence.

Siftwake accepts extracted UTF-8 text. Applications supply extraction, filesystem
events, authorization, and recovery or rebuild policy. The current published
interfaces are Rust and the local CLI. A C ABI remains a separate work item.

[Rust API](API.md) · [Historical architecture record](ARCHITECTURE.md) ·
[Current measurements](PERFORMANCE.md)
