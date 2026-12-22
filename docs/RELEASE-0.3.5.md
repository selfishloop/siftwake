# Siftwake 0.3.5

A write speed release. The pauses that made 0.3.4 a pre-release are gone from
loads and much rarer under steady updates, and small commits take less
time. Releases before 1.0 may still change the API and the format.

- The on-disk format is unchanged since 0.3.2 (see
  [Compatibility](#compatibility)).
- The C ABI stays at version 5; no call changed.

## Faster writes

- **Far fewer long pauses.** A commit no longer waits for a long merge:
  small runs merge beside it. On a large database commits also waited for runs
  that were already too full to merge; only runs a merge can still take count
  now. After a merge of many runs, a commit reuses what is known about hidden
  documents instead of reading every key again.
- **Searches sorted by date stay fast under updates.** A run cleaned of old
  versions keeps its date order. Before, such a search opened every matching
  document until maintenance had built the order again.
- **Small commits wait for the disk once instead of file after file.** The
  source, index, word and WAL files of a commit are synced at the same time.
  Nothing is published before all of them are durable.

Linux, Google n2-standard-4 with pd-ssd, 1 KB synthetic documents, release
build, every commit synced. Median of four alternating rounds on a
database of 10,000 documents; the longest commit is the worst of all rounds:

| Documents per commit | | 0.3.4 | 0.3.5 | SQLite | Tantivy |
| ---: | --- | ---: | ---: | ---: | ---: |
| 1 | p50 / p95 | 17 / 22 ms | 11 / 17 ms | 2.1 / 3.3 ms | 34 / 45 ms |
| 1 | longest | 1,449 ms | 56 ms | 67 ms | 68 ms |
| 1 | documents/s | 42 | 88 | 411 | 28 |
| 10 | p50 / p95 | 19 / 23 ms | 11 / 16 ms | 5.8 / 18 ms | 41 / 49 ms |
| 10 | longest | 42 ms | 57 ms | 67 ms | 85 ms |
| 10 | documents/s | 537 | 871 | 1,355 | 240 |
| 100 | p50 / p95 | 27 / 34 ms | 20 / 30 ms | 30 / 99 ms | 67 / 90 ms |
| 100 | longest | 873 ms | 47 ms | 184 ms | 115 ms |
| 100 | documents/s | 3,376 | 4,848 | 2,542 | 1,457 |
| 1,000 | p50 / p95 | 93 / 136 ms | 80 / 111 ms | 222 / 354 ms | 147 / 179 ms |
| 1,000 | longest | 510 ms | 131 ms | 1,076 ms | 211 ms |
| 1,000 | documents/s | 9,879 | 12,271 | 3,856 | 6,815 |
| 10,000 | p50 / p95 | 709 / 1,142 ms | 708 / 1,044 ms | 2,240 / 3,095 ms | 756 / 808 ms |
| 10,000 | longest | 1,363 ms | 1,098 ms | 3,661 ms | 859 ms |
| 10,000 | documents/s | 12,639 | 13,010 | 4,213 | 13,196 |

Loading 1 million documents, 1,000 per commit, four loads per version on one
machine:

| | 0.3.4 | 0.3.5 |
| --- | ---: | ---: |
| Longest commit | 1,579–1,635 ms | **158–223 ms** |
| Documents per second | 9,698–10,629 | **13,559–13,643** |
| Peak memory (RSS) | **85–90 MB** | 100–107 MB |

Under a steady load of inserts, updates, deletes and searches (100,000
documents, 3 readers, 30 minutes each, 0.3.4 measured the day before on the
same machine type; "slices" are the 10-second slices with such a commit or
search):

| | 0.3.4, fixed size | 0.3.5 | 0.3.4, growing | 0.3.5 |
| --- | ---: | ---: | ---: | ---: |
| Operations | 913,885 | **1,541,270** | 801,025 | **1,454,799** |
| Slices with search p99 over 150 ms | 23 of 178 | **0 of 179** | 26 of 177 | **0 of 179** |
| Slowest search | 1,121 ms | **37 ms** | 1,895 ms | **62 ms** |
| Slices with a commit over 300 ms | 90 | **30** | 103 | **9** |
| Longest commit | 4.3 s | **2.3 s** | 4.4 s | **2.9 s** |
| Private memory at the end | 127 MB | **89 MB** | 144 MB | **123 MB** |

## What it costs

- **Memory while loading**: about 15 MB more at 1 million documents (table
  above).
- **Searches at 1 million documents take about 8% longer** right after a load,
  for example 0.098 → 0.112 ms for a word in 1% of the documents and 0.76 →
  0.80 ms for one in half of them. The search code is as fast as before; the
  load leaves 16–18 runs instead of 15–17, and a search visits each. Private
  memory after searching is 32–41 MB instead of 23–25 MB. The next release
  starts with the merge rule behind this.

- **Fewer searches beside a writer that never pauses.** With one writer
  committing without a break, readers got 13–28% fewer searches per second
  than with 0.3.4 (8 readers: 5,146 → 4,116), and the median search took up to
  twice as long with 64 readers (0.84 → 1.63 ms). The machine was slower that
  day: without a writer it was 8–14% fewer. The rest goes to the writer, which
  commits faster. Under the steady, paced load above searches were faster.

## Compatibility

- 0.3.4 and 0.3.5 open each other's folders. Checked on Linux in both
  directions with 10,000 documents, further commits by each version in turn and
  64 searches by both.
- **From 0.3.1 the upgrade is still one-way.** Back up the whole folder
  first ([0.3.2 notes](RELEASE-0.3.2.md#compatibility)).
- What changed between 0.3.3 and 0.3.4, C ABI 5 included, is in the
  [0.3.4 notes](RELEASE-0.3.4.md).

## Checks

On the engine code of this release, on cloud machines
([suite](../tools/validation/README.md)), in the default and the light WAL
mode:

| | Linux (Ubuntu 24.04) | Windows |
| --- | --- | --- |
| Tests, C ABI included | 439 passed, 0 failed | 449 passed, 0 failed |
| Every result against an independent model | 10,000 and 100,000 documents | 10,000 documents |
| Processes killed at random points | 208 | 80 |
| Rounds on a really full disk | 270 | not run |
| Machine reset by force while writing | 20 times | 10 times |
| Steady load, 30 minutes per mode | fixed and growing | fixed size |

Everything in the table passed: no confirmed document lost, no wrong result.
Through the C ABI on Windows, commits took 105–108 ms at the median instead of
117–120 ms (50,000 documents); searches, opening and memory stayed within the
difference between rounds.

New tests cover commits beside a long merge and a database full of runs that
cannot merge, the date order of a cleaned run, and visibility after wide
merges; all fail on the earlier code. The power loss tests fail when the
wait for the parallel syncs is taken out.

**Not run:** loads of 2 and 8 hours, more than 4 CPU cores, 5 and 10 million
documents. **A forced reset does not test a physical SSD losing its own
cache.**

## Known limits

- A 1-document commit still takes several times as long as in SQLite; the
  optional light WAL (Rust API only) is on a level with it.
- More is written to disk than by Tantivy: 12.6 against 5.0 GB for the load of
  1 million documents (SQLite 21.9 GB).
- Under steady updates a single commit can still take up to 2.9 s. It then
  waits for a large merge while small runs pile up. This happens less often
  than in 0.3.4; the next release starts with it.
- The other limits of [0.3.4](RELEASE-0.3.4.md#known-limits) still apply: memory
  that glibc keeps under steady load, no relevance ranking yet.
