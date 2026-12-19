# Siftwake 0.3.3

Searching while writing is faster, and a damaged search cache no longer
takes the database down. Releases before 1.0 may still change the API and
the format.

- The on-disk format is the one of 0.3.2: either version opens the other's
  folder (see [Compatibility](#compatibility)).
- The C ABI is version 4 (`sw_abi_version`; 0.3.2: 2). Earlier calls and
  struct sizes are unchanged.

## Comparison

Three engines, one session, 50k Turkish Wikipedia documents, warm cache,
every page checked against an independent model
([report](THREE-ENGINE-50K-20261218.md)):

| | Siftwake 0.3.3 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | **19.5 ms** | 36.4 ms | 63.8 ms |
| Whole-word matching, first 50 results | **15.2 ms** | 28.7 ms | 33.4 ms |
| Disk after maintenance | 134.0 MB | **127.6–128.4 MB** | 223.3 MB |
| Peak private commit, 50k ingest | 25.5–27.8 MiB | 43.6–47.5 MiB | **17.9 MiB** |
| Committing a 32 MiB document (engine's share) | **17.7–18.9 MiB** | 250.0–250.3 MiB | 141.0–141.6 MiB |

Siftwake returned the fastest first page in 41 of 41 queries. The machine ran
1.3–1.5× faster than in the 0.3.2 session for every engine; compare within a
session.

## Search while writing

50k Turkish Wikipedia documents through the C ABI DLL, warm cache, one or
four readers beside a writer ([report](CONCURRENT-LOAD-50K-20261217.md)).
Each row compares the engine right before and after its own change, not
0.3.2 with 0.3.3:

| | Before | After |
| --- | ---: | ---: |
| Queries/s after a paced writer, no maintenance yet (1 reader) | 44 | **170** |
| Substring p50 in the same state | 12.4 ms | **0.8 ms** |
| Prefix and word by `mtime`, p95 while writing | 7–21 ms | **1.1–2.7 ms** |
| Writer with 4 readers, documents/s | 1,460 | **2,000** |
| Writer with 1 reader, documents/s | ~2,000 | **~2,435** |

- Merges write the gram lists and the `mtime` order of their output
  themselves, and revisions keep the word dictionary. Maintenance builds
  missing caches beside a running merge instead of after it.
- Metadata pages are read and decoded outside the shared page cache lock.
- A commit keeps using the handles it wrote its files with. On Windows each
  reopen cost 0.55–1 ms (virus scan).
- Substring search through the C ABI: the 5–8% lost in 0.3.2 is back.

## Damaged caches

`.idx` files are derived caches; the `.fdb` sources are the data.

- **A damaged word, gram or order cache no longer fails searches.** 0.3.2
  returned `Corrupt`, through the C ABI `SW_REBUILD_REQUIRED`, for a
  database whose sources were sound. Now the query runs without that cache
  and maintenance rebuilds it.
- `sw_tick` checks the caches found at open in the background and rebuilds
  damaged ones before other work.
- `sw_content_next_warning` tells the host that a cache is damaged and
  searches may be slower, and again when it is repaired.
- **On Windows no other program can write into an open index or cache
  file.** Blocks are checked once per open file, so such a write could
  change search results without an error.

## C ABI

- Version 3: `sw_format_version`, `sw_content_probe_format` and
  `SW_FORMAT_TOO_NEW`. A host can read a folder's format without opening or
  locking it, and a folder written by a newer format is no longer reported
  as `SW_REBUILD_REQUIRED`.
- Version 4: `sw_content_next_warning`; the stats field `reserved1` is now
  `damaged_index_runs`.
- A host that compares `sw_abi_version` for equality has to accept 4.

The Rust API gains `Database::damaged_index_runs` and
`Snapshot::damaged_index_runs`; the CLI gains `siftwake <folder> --format`.

## Compatibility

- 0.3.2 and 0.3.3 open each other's folders. Checked at 50k in both
  directions on 17 December with loads, maintenance, all queries and further
  writes; the format has not changed since.
- **From 0.3.1 the upgrade is still one-way.** Back up the whole folder
  first ([0.3.2 notes](RELEASE-0.3.2.md#compatibility)).

## Checks

- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`.
- `cargo test --workspace --no-fail-fast`, Windows x64: 396 passed, 0 failed, 29 ignored.
- **Process kills during deletes**, through the C ABI
  ([report](DELETE-KILL-50K-20261218.md)): 420 kills, 120 of them on 50k
  documents. Every acknowledged call was there after the reopen, the delete in
  flight was there whole or not at all, and no deleted document came back.

## Known limits

- **Loading uses more memory than 0.3.2**: peak private commit 34.7–35.4 MiB
  against 29.9–30.8 MiB (C ABI, 50k), because merges collect gram lists
  while they copy. Maintenance after the load takes 2.6–2.7 s against
  3.8–4.2 s.
- Runs of commits have no gram lists until maintenance: substring search
  slows down while commits pile up without `tick`.
- With a damaged cache, searches before the first ticks are slow (seconds to
  about a minute for the first 41 queries in every mode).
- The write protection of open files is Windows only. It does not cover a
  program that had the file open before Siftwake, or a disk that damages a
  block after it was checked.
- The process-kill tests do not simulate a power loss.
- After scattered deletes of many documents, substring queries can stay at
  8–12 ms instead of about 1 ms although maintenance is idle; results are
  correct. 0.3.2 does the same.
- Not measured: cold cache, Linux (no Linux build yet), more than 50k
  documents.

Reports: [concurrent load](CONCURRENT-LOAD-50K-20261217.md) ·
[release check](RELEASE-CHECK-0.3.3-20261217.md) ·
[format version](FORMAT-VERSION-20261216.md) ·
[substring decode](SUBSTRING-DECODE-50K-20261215.md) ·
[gram lists](GRAM-STREAM-50K-20261216.md) ·
[Release notes 0.3.2](RELEASE-0.3.2.md)
