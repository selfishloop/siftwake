# Siftwake 0.3.4 (pre-release)

A robustness release: power loss, full disks, damaged files, backups. It is
published as a pre-release because single-document commits can pause longer
than in 0.3.3 ([Speed](#speed-against-033)); 0.3.5 works on that. Releases
before 1.0 may still change the API and the format.

**Use it** if safety after a crash, live backups or databases with many
updates matter most to you. **Stay on 0.3.3** if you commit one document at a
time and cannot take a rare pause of up to about a second.

- The on-disk format is the one of 0.3.2 and 0.3.3 (see
  [Compatibility](#compatibility)).
- The C ABI is version 5 (`sw_abi_version`; 0.3.3: 4). Earlier calls are
  unchanged.

## Safety

- **Folders that did not open after an interruption now open**
  ([report](POWER-LOSS-20261219.md)):
  - a database whose very first creation was cut short (no documents in it);
  - a publication that reached the disk before the name of its source file, on
    file systems that persist names out of order (not Windows);
  - a light WAL ending in zeros (the light WAL is off by default);
  - a half-written C ABI marker file (no documents in it).
- **A full disk refuses the commit instead of closing the database.** Searches
  go on, and the same commit succeeds once there is space
  ([report](DISK-FAULTS-20261219.md)). In the light WAL mode a failed WAL
  write still closes the handle; acknowledged data stays.
- A temporary read error is reported as an I/O error, not as damaged data.
- Steady writing with commits of uneven sizes no longer ends in "Too many open
  files".
- A failed background merge no longer refuses the next commit.

## New

- **Backup while in use**: `Snapshot::backup`, `siftwake <folder> --backup
  <new>`, `sw_content_backup`. 50,000 documents (100 MB) take about 0.1 s.
- **Recovery**: `recover`, `--recover`, `sw_content_recover` write the sound
  documents of a damaged database to a new folder and name the lost ones
  ([report](BACKUP-RECOVERY-20261221.md)).
- **Full check while in use**: `start_check`, `--check`,
  `sw_content_check_start` ([report](INTEGRITY-CHECK-20261221.md)).
- **A damaged document no longer closes a C ABI session**: the call returns
  `SW_DATA_DAMAGED`, everything else goes on.
- One commit takes up to 10,000 ordinary documents (24 MiB index estimate; it
  was 4 MiB).

## Search

- **Fast after many updates and deletes.** With 1 million documents every
  search took 10–26 s after such changes; now 1.6 ms for a word and 82 ms for
  a rare substring ([report](FILTER-VISIBILITY-1M-20261222.md)).
- **Integer range together with a word**, over a field with very many different
  values: 20–35 s → 0.16 s at 1 million documents. Tantivy needs 5–19 ms, so
  this stays open.
- Prefix and word queries whose term has punctuation inside now return the
  right documents.

## Speed against 0.3.3

Linux, Google n2-standard-4 with pd-ssd, 1 KB synthetic documents, release
build, median of four alternating rounds. Every commit is synced.

| Documents per commit | | 0.3.3 | 0.3.4 |
| ---: | --- | ---: | ---: |
| 1 | p50 / p95 | **14.9** / 36 ms | 17.1 / **21** ms |
| 1 | p99, range of the rounds | **21–73 ms** | 21–452 ms |
| 1 | longest | **143 ms** | 1,050 ms |
| 10 | p50 / p95 | **15.8** / 40 ms | 18.3 / **22** ms |
| 100 | p50 / p95 | 24.5 / 75 ms | 25.1 / **32** ms |
| 1,000 | p50 / p95 | 131 / 308 ms | **86 / 169** ms |
| 10,000 | p50 | refused | **611 ms** |

| Documents per commit | 0.3.3, documents/s | 0.3.4, documents/s |
| ---: | ---: | ---: |
| 1 | **49** | 44 |
| 10 | 448 | **561** |
| 100 | 2,877 | **3,714** |
| 1,000 | 7,176 | **10,394** |

- The longest commit is also worse at 10 and 100 documents (571 and 785 ms
  against 90 and 202 ms).
- More is written to disk: 10.6 MB per commit of 1,000 documents (0.3.3:
  6.7 MB).
- Windows, 50,000 Wikipedia documents through the DLL: no measurable
  difference in commit, load or open time ([report](VERSUS-0.3.3-20261221.md)).
  That was measured before the merge rule changed. The final code was compared
  on Windows only with a build of the day before, without a clear difference.
- An exact count over 50,000 matches is about 7% slower than before the last
  search fixes, prefix and substring searches about 11% faster.

## Compatibility

- 0.3.3 and 0.3.4 open each other's folders. Checked on Linux in both
  directions with 5,000 documents, further writes by the other version, five
  searches and a full check. Keep a backup anyway: this is a pre-release.
- **From 0.3.1 the upgrade is still one-way.** Back up the whole folder
  first ([0.3.2 notes](RELEASE-0.3.2.md#compatibility)).
- A C ABI host that compares `sw_abi_version` for equality has to accept 5. A
  damaged document now gives `SW_DATA_DAMAGED` (-17) instead of
  `SW_REBUILD_REQUIRED`.
- Rust: a stored document that fails its checksum gives `Error::Damaged`
  instead of `Error::Corrupt`.

## Checks

On the engine code of this release, on cloud machines
([suite](../tools/validation/README.md)), in the default and the light WAL
mode:

| | Linux (Ubuntu 24.04) | Windows |
| --- | --- | --- |
| Tests, C ABI included | 434 passed, 0 failed | 444 passed, 0 failed |
| Every result against an independent model | 10,000 and 100,000 documents | 10,000 documents |
| Processes killed at random points | 208 | 80 |
| Rounds on a really full disk | 270 | not run |
| Machine reset by force while writing | 20 | 10 |
| Steady load, 30 minutes per mode | passed | passed |

No acknowledged document was lost and no search result was wrong.

**Not run:** loads of 2 and 8 hours, more than 4 CPU cores, 5 and 10 million
documents. **A forced reset does not test a physical SSD losing its own
cache.**

## Known limits

- Under load some searches are slow for a moment: in a few 10-second slices of
  the 30-minute Linux load, search p99 rose from 10–50 ms to 0.46 s (light WAL
  0.86 s). The cause is not known.
- Linux with glibc: private memory grew from 81 to 127 MB in 30 minutes of
  steady load, ever more slowly. With jemalloc the same load stayed at
  17–19 MB (4-minute runs), so this is memory the allocator keeps, not a leak we could
  find. Windows stayed at 18–21 MB.
- A 1-document commit takes 17 ms against 2 ms in SQLite; the optional light
  WAL (Rust API only) takes 1.8 ms.
- There is no relevance ranking yet; it is planned for 0.4.0.
- The limits of [0.3.3](RELEASE-0.3.3.md#known-limits) otherwise still apply.
