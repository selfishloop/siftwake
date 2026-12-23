# Siftwake 0.3.6

Steadier writes, faster hard searches and less memory while a database is
open. Releases before 1.0 may still change the API and the format.

- The on-disk format of documents and indexes is unchanged since 0.3.2. A new
  derived file, `run-N.masks.idx`, can be deleted at any time.
- **The C ABI is version 6**: a page can carry
  `SW_WARNING_DOCUMENT_SKIPPED` (see [Damaged documents](#damaged-documents)).

## Steadier writes

- **A commit no longer waits for a large merge at the run limit.** It merges
  any small neighbouring runs that fit, and hidden documents are carried over
  instead of counted again. Longest commit in 30 minutes of load on Linux:
  2,345 → 99 ms at a fixed size, 2,874 → 118 ms while growing.
- **Less written while indexing**: temporary lists are compact and stay in
  memory while small, 27–33% less data for a load of 1,000-byte documents.
- **Windows: files are closed in the background.** The virus scanner reads
  every written file when it is closed, about eight per commit, and the commit
  waited for it. Search p99 beside a writer: 8.8 → 6.4–6.8 ms.

## Faster searches

1 million documents, Linux, warm cache, first 50 results, median:

| | Before | 0.3.6 |
| --- | ---: | ---: |
| Part of an id, three letters (`1f3`) | 115 ms | 20 ms |
| Part of an id, four letters (`k1f3`) | 216 ms | 1.3 ms |
| Two letters that never occur (`zq`) | 1,382 ms | 117 ms |
| A word and a range over a field with many values | 105–125 ms | 0.1–1.4 ms |
| Opening the database | 655 ms | 12 ms |

Newest first, a word in half of 1 million documents: 20 → 2.8 ms
(both versions on one machine, two runs each). Words with fewer results are slower, see
[What it costs](#what-it-costs).

Beside one writer that never pauses, against 0.3.4 (100,000 documents, one
Linux machine, three runs):

| Readers | Searches/s | Commits in 15 s | Longest commit |
| ---: | ---: | ---: | ---: |
| 1 | 1,798 → 1,606 | 483 → 815 | 166 → 45 ms |
| 4 | 4,628 → 4,411 | 298 → 549 | 319 → 54 ms |
| 8 | 5,481 → 5,454 | 215 → 414 | 367 → 71 ms |

## Less memory

1 million documents, private memory of the process on Linux:

| | 0.3.5 | 0.3.6 |
| --- | ---: | ---: |
| After opening | 17 MB | 6.9 MB |
| After sorting by date | 31 MB | 7.8 MB |
| Peak resident memory while loading | 101 MB | 78 MB |

On Linux with glibc, memory freed by merges goes back to the system, at most
once a minute.

## Damaged documents

A search leaves out documents whose stored bytes are damaged and reports how
many (`Page.damaged_skipped`; `SW_WARNING_DOCUMENT_SKIPPED` in the C ABI). A
word, gram or order cache with a damaged header is reported and repaired.

## What it costs

- **Newest first, words with 100 to 1,000 results:** dates are read from the
  file instead of memory. At 1 million documents 0.44 → 1.49 ms for 1,000
  results and 0.37 → 0.47 ms for 100 (Tantivy 4.7 ms). Small databases keep up
  to 1 MB of dates in memory.
- **Windows, one very common word (`ve`) in document order:** about 1.0 → 2.0
  ms through the C ABI right after loading 50,000 documents; 0.14 ms in both
  versions later in the same run. The cause is not known. The other words
  measured are the same or faster.
- Searches with few or no results take up to 0.01 ms longer.
- Very short substrings with many results can take slightly longer (`e1`: 8.3
  → 11.6 ms; `lar`: 0.9 → 1.3 ms).
- With one reader beside a writer that never pauses, about 11% fewer searches
  than 0.3.4 while the writer commits 1.7 times as often.

## Checks

The standard suite ([what it runs](../tools/validation/README.md)) on this
engine code, in the cloud, with generated documents:

- 465 tests passed on Linux and 476 on Windows, 0 failed.
- 288 killed processes and 270 rounds on a full disk: every acknowledged
  document was there, no partly applied commit.
- 30 forced machine resets (20 Linux, 10 Windows): no acknowledged document
  was lost.
- Answers equal to a plain scan of the documents at 10,000 documents (Linux
  and Windows) and 100,000 (Linux), in both write modes.
- 30 minutes each of steady load at a fixed size and while growing, on Linux
  in the default mode. On Windows 30 minutes in each write mode.
- The C ABI through the DLL on Windows against 0.3.5, 50,000 Wikipedia documents: newest
  first is up to 40% faster for common words; one word is slower, see above.

After the suite only the version numbers and the documentation changed.

**Not run:** loads of 2 and 8 hours, more than 4 CPU cores in the comparisons
above, 5 and 10 million documents. **A forced reset does not test a physical
SSD losing its own cache.**

## Known limits

- On Windows a single commit can still take 150–340 ms under steady updates.
  In 30 minutes, 66 of 179 ten-second slices had one (95 in 0.3.5); a faster
  disk does not remove them. Longest commit: 610 → 337 ms.
- Loading 1 million documents wrote 8.2 GB (12.3 GB in 0.3.5; about 5 GB for
  Tantivy in an earlier run).
- Commits of 1 to 10 documents take about 10 ms; SQLite takes 2–6 ms. The
  opt-in light WAL layer takes 2–3 ms.
- No relevance ranking yet; it is the subject of 0.4.0.
