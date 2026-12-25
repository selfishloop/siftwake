# Siftwake 0.4.0-beta.2

A smaller database, faster loads, and commits of any size. This is a
**pre-release**: 0.3.6 stays the current stable version.

- The search files have a new format. Older ones stay readable or are rebuilt
  from the documents; the documents themselves are stored as before. No
  further format change is planned before 0.4.0.
- The C ABI stays version 7. Its batches lose their limit of 10,000 records.

## Smaller files

1 million generated documents, after maintenance: 1,413-1,418 MB in beta 1,
1,116 MB now; Tantivy 0.27.0 takes 1,035 MB.

## Commits of any size

A commit was limited to 10,000 mutations and 64 MiB. A larger one is now
written as several runs that one manifest publishes, so that all of it is
there or nothing is. 1 million generated documents in one commit, Linux, four
cores, one run each:

| | Siftwake | Tantivy 0.27.0, one writer thread |
| --- | ---: | ---: |
| Time | 47.6 s | 56.7 s |
| Peak resident memory | 92 MB | 400 MB |
| CPU time | 147 s | 115 s |
| Written to disk | 4,657 MB | 1,398 MB |
| Database afterwards | 942 MB | 808 MB |

A commit cut short by a crash leaves its files until the next publication
removes them. [Measurements](benchmarks/beta2-20261225/one-commit/results.txt)

## Faster loads

50,000 Wikipedia documents, Linux, four cores. Words are collected on up to two
threads and large commits compress documents on another one.

| | Before | Now | Tantivy | SQLite |
| --- | ---: | ---: | ---: | ---: |
| Commits of 10,000 | 4.6 s | 3.7 s | 7.5 s | 15.2 s |
| Commits of 500 | 7.8 s | 7.3-7.6 s | 13.2 s | 15.9 s |

"Before" is this release without the changes to loading. Siftwake is the
median of three runs, the others are one run each.

## Faster relevance searches

600 random queries on the same documents, first 10 with documents, warm cache,
median:

| | Siftwake | Tantivy | Siftwake faster in |
| --- | ---: | ---: | ---: |
| Whole words | 0.11 ms | 0.21 ms | 583 of 600 |
| Words that start with the term | 0.15 ms | 0.21 ms | 370 of 600 |
| Whole words, keys only | 0.04 ms | 0.03 ms | 180 of 600 |

Tantivy searches whole words in all three.

On Linux the search files are memory-mapped. Document files are not.

## Against Tantivy and SQLite

50,000 Wikipedia documents, Windows, 4 logical processors, warm cache, results
in key order:

| | Siftwake | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | 20.7 ms | 47.8 ms | 68.2 ms |
| Load and maintenance | 12.2-12.3 s | 19.6 s | 19.4-19.7 s |
| Disk after maintenance | 132.7-134.1 MB | 128.4 MB | 223.3 MB |
| Peak memory while loading (private commit) | 26.6-29.7 MiB | 43.0-43.8 MiB | 17.7-17.8 MiB |

[Report](THREE-ENGINE-50K-20261225.md)

## C ABI

The surface is unchanged. The DLL on Windows, 50,000 Wikipedia documents, warm,
two runs each, median of 41 queries:

| | 0.4.0-beta.1 | 0.4.0-beta.2 |
| --- | ---: | ---: |
| Whole word | 0.09-0.10 ms | 0.08 ms |
| Start of a word | 0.15-0.16 ms | 0.11-0.12 ms |
| Substring | 0.24-0.25 ms | 0.21-0.22 ms |
| Whole word, newest first | 0.18-0.20 ms | 0.12-0.13 ms |
| Start of a word, newest first | 0.22-0.24 ms | 0.16 ms |
| Substring, newest first | 0.29-0.32 ms | 0.26 ms |

## Fixed

- On Linux, an open that failed could leave the database "already open" for a
  moment when the program was starting another process at the same time.

## Known limits

- **Open files grow with the database:** about 97 at 1 million documents. By
  calculation a database of about 10 million no longer opens under a limit of
  1,024 open files, common on Linux. Raise it with `ulimit -n`. Planned for
  beta 3.
- **More memory than 0.3.6 in some steps:** peak while loading 50,000 documents
  27-30 instead of 23-25 MiB, maintenance after very large documents 9.6
  instead of 5.6 MiB (private commit, Windows).
- A range filter with few or no results can take 0.3 ms longer, depending on how
  the files of a database came out. Seen since 0.3.6; the cause is not known.
- On Windows a commit can still take more than 150 ms; the longest in 30
  minutes was 435 ms.
- Word-start relevance is slower than Tantivy for three terms (0.29 to 0.25 ms)
  and for terms taken from titles (0.15 to 0.10 ms).
- Relevance with `Match::Substring` is still slow for terms of one or two
  letters, and two of the measured queries became slower than in beta 1.

## Checks

The standard suite of 25 December 2026, in both commit modes, all PASS:

- Tests: Linux 505, Windows 513, no failures.
- Killed processes: 104 rounds in each mode on Linux, 40 on Windows; no
  acknowledged write lost.
- Forced machine resets: 40 of 40 on Linux, 10 of 10 on Windows.
- Full disk: 135 rounds in each mode; every refused operation left a sound
  database.
- Answers compared with a reference, up to the large set: no wrong answer.
- 30 minutes of writes and searches at once, twice in each mode on Linux and
  once on Windows: no wrong answer. Medians over ten-second slices, commit
  p50 / p99 and longest: Linux light 6.3 / 22 ms, 80 ms; Linux direct 15 / 35 ms,
  137 ms; Windows light 11 / 48 ms, 433 ms; Windows direct 49 / 87 ms, 435 ms.
- Same machine as beta 1, 100,000 documents, 72 searches: 42 are more than 10%
  faster, 7 slower. Six of those are the range filter above, by up to 0.3 ms.

A first run found the lock error above and a race in a test. Both were fixed;
the first Linux machine and Windows then ran again from the start. The second
Linux machine (commit speed, scale, large answers, direct load) ran the code
without the lock fix. [Raw results](benchmarks/suite/)

**Not run:** loads of 2 and 8 hours, 5 and 10 million documents, machines with
fewer than four cores. **A forced reset does not test a physical SSD losing its
own cache.**
