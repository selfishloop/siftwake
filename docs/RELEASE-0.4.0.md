# Siftwake 0.4.0

Best matches first, light commits by default, commits of any size, smaller
files and faster loads. This is the current stable version; it collects the work
of three betas and what was added after them. Releases before 1.0 may still
change the API and the format.

## Before you upgrade

- **Back up the database folder.** A 0.3.6 database opens as it is, and
  maintenance rebuilds its search files in the new format. Until then relevance
  reads the documents instead and is slower. Going back to 0.3.6 with the same
  folder was not tested.
- **The C ABI is version 9** (0.3.6: 6). See [C ABI](#c-abi).
- **Small commits are light by default.** `streamed_wal_layer: false` in `Options`
  brings the old way back (C ABI: `SW_OPEN_DIRECT_COMMITS`).
- **`maintain_idle` no longer reads the whole database on every call**, only the
  files written since the last one. Run a full check from time to time:
  `check_now`, or `start_check` for one in the background.
- **Maintenance merges large files by itself**, which needs free disk space for a
  second copy of them. `Options::large_merges: false` turns it off (C ABI:
  `SW_OPEN_NO_LARGE_MERGES`).

## Best matches first

`Sort::Relevance` ranks by BM25: rare terms, frequent use in a document, short
documents and titles count more, and a whole word counts more than a part of
one. Every term is still required, and the end of a word may be missing as
before.

600 random queries of one to three terms, first 10 results **with their documents**,
median, one reader, Linux, four cores, warm cache:

| | Siftwake | Siftwake, one file ᵃ | Tantivy 0.27.0 | Tantivy, one segment ᵃ |
| --- | ---: | ---: | ---: | ---: |
| 50,000 Wikipedia documents: whole words | **0.09 ms** | **0.08 ms** | 0.26 ms | 0.23 ms |
| Words that start with the term ᵇ | **0.13 ms** | **0.11 ms** | 1.37 ms | 0.73 ms |
| 1 million short passages of them: whole words | **0.10 ms** | **0.06 ms** | 0.26 ms | 0.16 ms |
| Words that start with the term ᵇ | **0.19 ms** | **0.12 ms** | 2.70 ms | 1.14 ms |
| *Keys only* ᶜ, 50,000 documents: whole words | **0.03 ms** | **0.02 ms** | 0.08 ms | 0.03 ms |
| *Keys only* ᶜ, 1 million passages: whole words | **0.08 ms** | **0.04 ms** | 0.19 ms | 0.05 ms |

- ᵃ After `merge_all` in Siftwake and a merge of all segments in Tantivy; the
  other columns are as each engine leaves its files by itself.
- ᵇ The default in Siftwake. Tantivy has no ready query for whole words and word
  starts together; ours is built from its prefix query, and a faster one may exist.
- ᶜ Easier work: Tantivy returns only its internal document number.
- With documents and whole words, Siftwake was faster than Tantivy in 597 of 600
  queries on the documents and 599 of 600 on the passages.
- Tantivy is faster for a single rare word with keys only when both are in one
  file (0.007 against 0.010 ms). Its whole-word search was also faster than our
  default word-start search in 70 of 600 queries on the documents and 164 of 600
  on the passages, mostly with two or three terms.
- Bold: the faster of the two in the same state.
- The passages are the same texts cut after 300 bytes. 1 million long documents
  were not measured, and neither was a cold cache.

[Raw data](benchmarks/final-20261228/results.txt)

## Light commits

A commit of at most 128 mutations and 8 MiB is one synced append to the log and
can be searched at once; its index files are written later in the background. It
is as durable as before. At the same write rate (beta 1, 100,000 documents, three
readers):

| | Direct | Light (default) |
| --- | ---: | ---: |
| Linux: commit p50 / p99 | 13.5 / 21.5 ms | 7.4 / 16.1 ms |
| Linux: search p50 / p99 | 1.43 / 5.3 ms | 1.69 / 4.8 ms |
| Windows: commit p50 / p99 | 47 / 79 ms | 20 / 34 ms |
| Windows: search p50 / p99 | 1.09 / 4.2 ms | 1.22 / 3.5 ms |

## Commits of any size

A commit was limited to 10,000 mutations and 64 MiB. A larger one is now written
as several runs that one manifest publishes: all of it is there, or nothing is. 1
million generated documents in one commit (beta 2, Linux, four cores, one run
each) took 48 s with a peak of 92 MB of resident memory; Tantivy, with one writer
thread, 57 s and 400 MB.

## Smaller files, faster loads

- 1 million generated documents take 1,066 MB after maintenance instead of about
  1,415 MB; Tantivy 1,035 MB.
- 50,000 Wikipedia documents, commits of 500, the same Windows machine on two
  days: 15.2-15.5 s with 0.3.6, 11.8-12.5 s now (Tantivy 19.9-20.4, SQLite
  20.2-20.5).

## Fewer and larger files

Siftwake keeps a large database in several files, and every search visits all
of them. New since beta 3: once eight full files (about 100,000 documents or 64
MiB each) have come together, maintenance merges them into one of up to about a
million documents, beside searches and writes. 1 million short passages of
Wikipedia, Linux, the first 10 by relevance with documents, 600 queries, median:

| | Without | By itself (default) | After `merge_all` |
| --- | ---: | ---: | ---: |
| Files of documents | 14-15 | 7-8 | 1 |
| Whole words | 0.17 ms | 0.11 ms | 0.06 ms |
| Words that start with the term | 0.28 ms | 0.19 ms | 0.12 ms |
| Load | 41 s | 42 s | 50 s |
| Written | 3.0 GB | 3.3 GB | 3.8 GB |
| Peak of the process's own memory while loading | 51-54 MB | 72-76 MB | not measured |

`merge_all` (or `start_merge_all`, which returns at once) merges everything into
one file for every million documents or GiB of stored text. Call it after a large
load, or from time to time. [Measurements](benchmarks/speed-20261227/README.md)

## Open files

On Linux Siftwake keeps to half of the limit of the process (`ulimit -n`) for
the files of its runs. 1 million documents open and search with a limit of 64;
300,000 documents load with 128.

## Against Tantivy and SQLite

50,000 Wikipedia documents, Windows, 4 logical processors, warm cache, results in
key order, not ranked:

| | Siftwake | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | 20.6 ms | 45.3 ms | 72.7 ms |
| Whole words, first 50 results | 16.9 ms | 36.9 ms | 42.2 ms |
| Load and maintenance | 11.8-12.5 s | 19.9-20.4 s | 20.2-20.5 s |
| Disk after maintenance | 130.1-132.5 MB | 128.4 MB | 223.3 MB |
| Peak memory while loading (private commit) | 27.5-31.2 MiB | 41.6-44.1 MiB | 17.7-17.8 MiB |
| Maintenance after 2-32 MiB documents | 515-538 ms | 4-5 ms | 1,115-1,144 ms |

[Report](THREE-ENGINE-50K-20261227.md)

## C ABI

- Version 7: `SW_ORDER_RELEVANCE`, and `sw_content_open_with` with
  `SW_OPEN_DIRECT_COMMITS` and `SW_OPEN_STORE_TITLES`. Batches lost their limit
  of 10,000 records in beta 2.
- Version 8: `sw_content_merge_all`.
- Version 9, new since beta 3: `SW_OPEN_NO_LARGE_MERGES`. Ticks merge large files
  by themselves without it.

The DLL on Windows, 50,000 Wikipedia documents, warm, newest first, two runs each,
median of 41 queries:

| | 0.4.0-beta.3 | 0.4.0 |
| --- | ---: | ---: |
| Whole word | 0.11-0.12 ms | 0.12 ms |
| Start of a word | 0.14-0.15 ms | 0.15 ms |
| Substring | 0.24-0.27 ms | 0.26 ms |
| Commit of 500, median | 110-112 ms | 103-104 ms |
| Open | 3.3-3.6 ms | 3.6 ms |

## What it costs

- **More memory while a large database is written.** Loading 1 million documents:
  a peak of 103-147 MB of private memory on Windows, 48-50 MB in beta 3; on Linux
  210 MB resident with mapped files, 352 MB with the maintenance after it (78 MB
  while loading with 0.3.6). A process that wrote for two hours held 180-190 MB of
  private memory; it stopped growing after one. A program that only searches 1
  million documents holds about 8 MB.
- The median search beside a writer is 12 to 18% slower with light commits.
- Large merges write about 8% more data in a load of 1 million documents.

## Known limits

- **With direct commits (not the default) a commit can take over a second.** In a
  two-hour load on Linux that grew from 200,000 to 510,000 documents the longest
  took 1.57 s; 8 of 718 ten-second slices had one over 300 ms. The cause is not
  known. With light commits the longest was 110 ms in the same load.
- On Windows the longest commit in 30 minutes was 224 ms, 360 ms with direct
  commits. Loading 1 million documents it was 0.40, 0.51 and 0.70 s in three runs
  (beta 3: 0.43 and 0.48 s), and up to 1.7 s during a large merge beside searches
  that fill every core.
- A range filter can take 0.3-0.4 ms longer, depending on how the files of a
  database came out. Seen since 0.3.6; the cause is not known.
- Relevance with `Match::Substring` is slow for three or more very common pieces,
  10 to 55 ms on 50,000 documents, and for a single letter beside another term.
  The C ABI refuses substring terms of fewer than three letters.
- Loading with a limit of 64 open files fails on Linux.
- Linux with glibc: the allocator keeps free memory of a process under steady
  load. `MALLOC_ARENA_MAX=2` in the environment brought it from 73-76 to 23 MB
  in beta 3, with 2% fewer operations.
- With a cold cache, opening and the first relevance search are slower than
  Tantivy (beta 1: 73 against 32 ms at 1 million documents).

## Checks

The standard suite of 27 December 2026, in both commit modes, all PASS:

- Tests: Linux 539, Windows 547, no failures.
- Killed processes: 104 rounds in each mode on Linux, 40 on Windows; no
  acknowledged write lost.
- Forced machine resets: 20 of 20 on Linux, 10 of 10 on Windows.
- Full disk: 150 rounds in each mode; every refused operation left a sound
  database.
- Answers compared with a reference, up to the large set: no wrong answer.
- **Loads of 2 and 8 hours, for the first time**, Linux, writes and searches at
  once, in each commit mode: no error, no wrong answer, a sound full check at the
  end and nothing wrong after opening again.

| Commit p50 / p99, longest | Light (default) | Direct |
| --- | ---: | ---: |
| 2 hours, growing to about 510,000-550,000 documents | 9.7 / 36 ms, 110 ms | 13.5 / 36 ms, 1,572 ms |
| 8 hours at 200,000 documents | 8.0 / 27 ms, 277 ms | 11.9 / 31 ms, 112 ms |

(p50 and p99: medians over ten-second slices.) Over the 8 hours neither mode slowed
down by more than a few percent, and memory stayed at or below 102 MB of private
memory.

The checks ran on the release code before its version number was set. After them
only the documentation, that number and one C ABI test changed: the test read a
figure that is absent while files are still being removed. Automatic
large merges ran in the two-hour loads; the eight-hour ones are most likely too
small for them. [Raw results](benchmarks/suite/)

**Not run:** 5 and 10 million documents, 1 million long documents, loads of hours
on Windows, machines with fewer than four cores, the C ABI at 1 million documents.
**A forced reset does not test a physical SSD losing its own cache.**

Earlier notes: [beta 3](RELEASE-0.4.0-beta.3.md) · [beta 2](RELEASE-0.4.0-beta.2.md) ·
[beta 1](RELEASE-0.4.0-beta.1.md).
