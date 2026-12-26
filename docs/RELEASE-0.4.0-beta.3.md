# Siftwake 0.4.0-beta.3

Few open files on Linux, one file for the whole database on request, faster
counts and relevance searches, shorter maintenance. This is a **pre-release**: 0.3.6 stays the current stable version,
and 0.4.0 follows without new features.

- The file format is that of beta 2.
- The C ABI is version 8: one new function, `sw_content_merge_all`.
- **Changed:** `maintain_idle` no longer reads the whole database on every call,
  only the files written since the last one. Damage in old documents that nothing
  reads is now found by a full check, so run one from time to time: `check_now`,
  or `start_check` for one in the background.

## Open files

On Linux the number of open files grew with the database, and about 10 million
documents would by calculation have reached the common limit of 1,024. Siftwake
now keeps to half of the limit of the process (`ulimit -n`) for the files of its
runs and opens the others when they are read. A database of 1 million documents
opens and searches with a limit of 64, where it did not open before; 300,000
documents load with 128. Loading with 64 still fails, and 10 million documents
were not tried. Windows has no such limit and is unchanged.

## One file for everything, on request

Siftwake keeps a large database in several files so that old documents are not
rewritten again and again: 17 for 1 million short documents. Every search visits
all of them. `merge_all` merges them into one, or into one for every million
documents or GiB of stored text. It **never starts by itself**: call it after a
large load, or from time to time. `start_merge_all` returns at once and
`poll_maintenance` does the rest while reads and writes go on.

1 million generated documents, Linux, four cores:

| | Before | After |
| --- | ---: | ---: |
| Files of documents | 17 | 1 |
| Private memory of a program that only searches | 14 MB | 5.8 MB |
| Disk | 1,117 MB | 1,062 MB |

It took 18-20 s and wrote 1.35 GB. While it runs:

- **Disk:** a second copy is needed; the folder grew to 2.3 GB.
- **Memory:** a peak of 106 MB of private memory, 138 MB beside a writer; on
  Windows 143-187 MB.
- **Commits** of 50 documents beside it: median 13 to 20 ms, longest 147-325 ms;
  on Windows 46-52 to 62-69 ms, longest 351-546 ms.

- **Closing** gives the merge up and took 0.2-1.6 s; no document is lost.

Relevance searches on 50,000 Wikipedia documents, from two files to one, 600
queries, first 10, median: 0.128 to 0.112 ms with documents (default matching;
Tantivy, whole words, 0.213) and 0.031 to 0.023 ms for whole words with keys only
(Tantivy 0.026).

Documents replaced or deleted later in the large file keep their space until the
next call. Without a call nothing changes.
[Measurements](benchmarks/merge-all-20261226/results.txt)

## Faster searches

1 million generated documents, Linux, four cores, warm cache, median:

| Number of results of a word found in | 0.4.0-beta.2 | 0.4.0-beta.3 |
| --- | ---: | ---: |
| 50% of the documents | 7.7 ms | 4.6 ms |
| 10% of the documents | 1.67 ms | 1.02 ms |
| 1% of the documents | 0.30 ms | 0.21 ms |

Relevance, 600 random queries on 50,000 Wikipedia documents, first 10 with
documents, Linux, warm cache, median. The results are those of beta 2:

| | 0.4.0-beta.2 | 0.4.0-beta.3 | Tantivy 0.27.0, whole words |
| --- | ---: | ---: | ---: |
| Whole words | 0.104 ms | 0.097 ms | 0.212 ms |
| Words that start with the term (default) | 0.146 ms | 0.130 ms | 0.212 ms |
| Inside words | 0.63 ms | 0.33 ms | - |
| Whole words, keys only | 0.038 ms | 0.031 ms | 0.027 ms |

Faster than Tantivy in 592, 419 and 267 of the 600 queries (rows one, two and
four). Tantivy looks for whole words in every row. The beta 2 and the inside-word
numbers are of an earlier run on the same machine.
[Measurements](benchmarks/relevance-20261226/second/results.txt),
[earlier run](benchmarks/relevance-20261226/results.txt)

Relevance inside words with short pieces was slow: two letters had no list of
their own and the whole word list was read. They are now found from the lists of
three letters, and with common pieces the documents that can score high are
looked for first. The first 10 results are the same. 50,000 Wikipedia documents,
Linux, warm cache:

| | Before (26 December) | 0.4.0-beta.3 |
| --- | ---: | ---: |
| `ve bir` | 19.8 ms | 1.8 ms |
| `ka mi` | 45 ms | 5.3 ms |
| `ol ka` | 65 ms | 7.9 ms |
| `an ve su` | 98 ms | 7.6 ms |
| 130 random searches of two or three pieces of 2-4 letters, mean | 36 ms | 10 ms |
| The slowest of them | 120 ms | 55 ms |

The same work in both engines, mean of 440 queries by group, keys only
(Tantivy returns only its internal document number here):

| | Siftwake | Tantivy |
| --- | ---: | ---: |
| Whole words: one word | 0.013-0.023 ms | 0.005-0.009 ms |
| Whole words: two, three, a title | 0.057, 0.060, 0.028 ms | 0.087, 0.081, 0.033 ms |
| Word starts: one word | 0.017-0.026 ms | 0.21-0.22 ms |
| Word starts: two, three, a title | 0.15, 0.19, 0.09 ms | 0.74, 1.01, 0.60 ms |

Tantivy has no ready query for whole words and word starts together; ours is
built from its prefix query, and a faster one may exist.
[Measurements](benchmarks/short-terms-20261226/README.md)

100,000 documents with a writer at work, slowest 1% of the searches: 5.9 to
3.9 ms with four readers, 11.2 to 7.5 ms with eight.

## Shorter maintenance

50,000 Wikipedia documents, Linux, four cores, warm cache, median of five:

| `maintain_idle` | 0.4.0-beta.2 | 0.4.0-beta.3 |
| --- | ---: | ---: |
| After documents of 2, 8 and 32 MiB | 568 ms | 306 ms |
| Nothing to do | 247 ms | 41 ms |
| Peak of the engine's own memory, large documents | 7.3 MiB | 5.1 MiB |

`poll_maintenance`, which the C ABI uses, takes 407 instead of 484 ms after the
large documents. [Measurements](benchmarks/large-maintain-20261226/results.txt)

## Fixed

- A second `maintain_idle` right after the first could delete temporary files of
  a search cache that was still being built. The call then failed with "not
  found", or the cache was built later. Documents were not affected. 0.3.6 has
  the same error.
- Windows: a maintenance call could fail with "used by another process" when a
  search was just closing the files of a run that had been merged away.
  Documents were not affected. Such a file is now left and tried again. The code
  is the same in beta 2.

## C ABI

New: `sw_content_merge_all`; the other functions are unchanged. The DLL on Windows, 50,000 Wikipedia documents, warm,
two runs each, median of 41 queries:

| | 0.4.0-beta.2 | 0.4.0-beta.3 |
| --- | ---: | ---: |
| Whole word | 0.11-0.12 ms | 0.11 ms |
| Start of a word | 0.15-0.16 ms | 0.14 ms |
| Substring | 0.23-0.25 ms | 0.25 ms |
| Commit of 500, median | 97-99 ms | 97-106 ms |
| Open | 3.0-3.4 ms | 3.3-3.4 ms |

## Known limits

- On Linux with glibc a process under steady load holds a few MB more than with
  beta 2: 73-76 instead of 68-74 MB of private memory after 10 minutes, more
  after 30. The engine itself uses the same 6 MB; the rest is free memory that
  the allocator keeps. `MALLOC_ARENA_MAX=2` in the environment brought the
  process to 23 MB, with 2% fewer operations.
  [Measurements](benchmarks/allocator-20261226/results.txt)
- A range filter with few or no results can take 0.3 ms longer, depending on how
  the files of a database came out. Seen since 0.3.6; the cause is not known.
- Relevance with `Match::Substring` is still slow for three or more very common
  pieces, 10 to 55 ms on 50,000 documents, and for a single letter beside
  another term. The C ABI refuses substring terms of fewer than three letters.
- Slower than Tantivy: whole words with keys only for a single term (rare words 0.013
  to 0.006 ms), word-start relevance for titles (0.113 to 0.103 ms), and maintenance after very large documents (306 to
  about 4 ms; Tantivy does not merge there).
- On Windows a commit can still take more than 150 ms. The longest in 30
  minutes was 873 ms, 357-489 ms in four earlier runs of beta 3 and 431-435 ms
  in two of beta 2. The cause is not known.

## Checks

The standard suite of 26 December 2026, in both commit modes, all PASS:

- Tests: Linux 527, Windows 534, no failures.
- Killed processes: 104 rounds in each mode on Linux, 40 on Windows; no
  acknowledged write lost.
- Forced machine resets: 20 of 20 on Linux, 10 of 10 on Windows.
- Full disk: 150 rounds in each mode; every refused operation left a sound
  database.
- Answers compared with a reference, up to the large set: no wrong answer.
- 30 minutes of writes and searches at once, twice in each mode on Linux and
  once on Windows: no wrong answer. Medians over ten-second slices, commit
  p50 / p99 and longest: Linux light 6.3-8.1 / 22-27 ms, 81 ms; Linux direct
  11-12 / 28-32 ms, 108 ms; Windows light 10 / 49 ms, 519 ms; Windows direct
  46 / 90 ms, 873 ms.
- Beta 2 in the same run, 100,000 documents, 72 searches: 7 more than 10% slower
  (by at most 0.015 ms), 24 more than 10% faster. Commits of 1, 10 and 100
  documents were 12-14% faster.

A first run on Windows failed in two tests that expected too much of the system;
the tests were corrected, not the engine, and Windows ran again from the start.
One of them damages documents of an open database. Windows does not allow that, so
this test runs on Linux only. [Raw results](benchmarks/suite/)

**Not run:** the comparison with Tantivy and SQLite on Windows (the front page
shows that of beta 2), loads of 2 and 8 hours, 5 and 10 million documents,
machines with fewer than four cores. **A forced reset does not test a physical SSD
losing its own cache.**
