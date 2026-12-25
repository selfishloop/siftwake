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

## Known limits

- **Open files grow with the database:** about 97 at 1 million documents. By
  calculation a database of about 10 million no longer opens under a limit of
  1,024 open files, common on Linux. Raise it with `ulimit -n`. Planned for
  beta 3.
- Word-start relevance is slower than Tantivy for three terms (0.29 to 0.25 ms)
  and for terms taken from titles (0.15 to 0.10 ms).
- Relevance with `Match::Substring` is still slow for terms of one or two
  letters, and two of the measured queries became slower than in beta 1.

## Checks

The results of the standard suite are added here before the release.
