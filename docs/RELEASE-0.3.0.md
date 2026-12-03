# Siftwake 0.3.0

A storage and performance release. The Rust API, the JSON Lines protocol and
the C ABI are unchanged from 0.2.0; the on-disk format of new runs changed.
Releases before 1.0 may still change the API and the format.

## Highlights

- **Word dictionaries at commit time (SWWRD004).** Every commit and merge
  writes its run's word dictionary, on its own thread while the run is
  written. Word and prefix queries no longer wait for maintenance, and the
  text trigram index is gone.
- **Substring matching from a gram file (SWGRM001).** Maintenance builds, per
  run, trigram lists over the dictionary's words (not over documents). On the
  50k corpus it takes 11.9 MB; a missing file only makes substring queries
  slower.
- **Compressed document bodies.** Each stored document of 128 B to 256 KiB is
  compressed with LZ4 (`lz4_flex`, safe decoder) on its own when that makes
  it smaller, so one result still reads one
  document. Merges copy stored bytes without decoding them.
- **Faster writes.** Large commits copy staged bytes into the run and skip
  the WAL frame; a written run is opened from the builder's state without
  reading its source or index back; builder spools stay in memory up to
  128 KiB.
- **Faster open.** Seal v3 (binary body, MET04 root check) and masks taken
  from the writer's cache: open to first result 26.0 ms in 0.2.0, 5.4 ms now.
- **Less memory for large documents.** The word path takes a document's text
  in 64 KiB pieces: committing a 32 MiB document raises the engine's peak by
  33 MiB (65 MiB before the fix, 38 MiB in 0.2.0; Tantivy 250, SQLite
  141). Order caches read only a document's fields: maintenance after the
  large documents peaks at 34.8 MiB instead of 67.
  [Commit peak](LARGE-PEAK-50K-20261203.md) ·
  [Maintenance peak](MAINTAIN-PEAK-50K-20261203.md) ·
  [Memory per phase](THREE-ENGINE-RAM-50K-20261203.md)
- **Mapped reads on Windows.** Document bodies under a source lease, word
  dictionaries, gram files and MET04 pages are read through read-only mapped
  views once a file has had 64 positional reads. Windows refuses to shrink a
  mapped file, so a mapped page cannot vanish under a reader. Other platforms
  keep positional reads.

## Measured (50k Turkish documents, same session, 3 December)

Siftwake, Tantivy and SQLite FTS5 in the same harness and session, prefix
matching, 500 documents per commit, warm cache; every page of every engine
checked against an independent model. Tantivy runs with its own `lz4_flex`
setting. Ranges are the two blocks.

| | Siftwake 0.3.0 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first page + 50 documents, sum of medians | **19.6 ms** | 33.4 ms | 65.8 ms |
| Exact count + 50 documents | **23.1 ms** | 37.8 ms | 100.0 ms |
| With 2–32 MiB documents in the results | **257.2 ms** | 967.1 ms | 1,182.0 ms |
| Ingest + maintenance | **10.3–11.8 s** | 11.9–13.0 s | 14.0–14.4 s |
| Commit of 500 documents, p50 | **66–76 ms** | 117–124 ms | 119–123 ms |
| Ingest peak private commit | 23.2–24.1 MiB | 44.9–46.8 MiB | **17.8 MiB** |
| Retained disk | 169.6 MB | **127.6–128.4 MB** | 223.3 MB |
| Warm open to first result, p50 | **5.4 ms** | 6.4 ms | 5.5 ms |
| Single update until visible, p50 | 26.6 ms (2.4 ms with the light WAL) | 44.7 ms | **2.3 ms** |
| Maintenance after 2–32 MiB documents | 983–1,015 ms | **4.4–4.7 ms** | 745–777 ms |

- Siftwake returned the fastest first page in 40 of the 41 queries; the one
  it trails, by 0.02 ms.
- Word matching: 16.6 ms against 30.0 and 35.2 ms for the same first pages.
- Against 0.2.0 (28 November, another session): first page 22.8 → 19.6 ms,
  ingest + maintenance 20.4–21.5 → 10.3–11.8 s, disk 270.5 → 169.6 MB, open
  to first result 26.0 → 5.4 ms.
- Memory is the operating system's private commit for the whole benchmark
  process.

[Three-engine report](THREE-ENGINE-50K-20261203.md) ·
[Mapped reads](MMAP-READS-50K-20261202.md) ·
[Disk breakdown](DISK-BREAKDOWN-50K-20261202.md) ·
[Performance](PERFORMANCE.md) · [Open work](OPEN-WORK.md)

## Storage compatibility

- New runs write SWWRD004 dictionaries, LZ4 bodies (OFZ1) and seal v3.
  0.2.0 refuses databases written by 0.3.0 with `Corrupt("binary payload:
  binary header")` and leaves them intact (50k check: no file changed, every
  document verified by 0.3.0 afterwards).
- **Upgrading a 0.2.0 database:** it opens and returns the same results
  (50k check: every document verified, every page equal to the model). Its
  SWWRD003 dictionaries are refused, and without the removed trigram index
  those runs answer by scanning documents until maintenance rebuilds their
  dictionaries: 41 queries took 25 s before and 20 ms after one
  `maintain_idle`. Run maintenance once after upgrading.
- Bodies written by 0.2.0 stay uncompressed, also through merges. Re-import
  the data to get the smaller footprint (270.5 MB against 169.6 MB at 50k).
  [Upgrade check](UPGRADE-020-50K-20261203.md)
- 0.1 fixtures still open without rewriting their bytes.

## Known limits

- Maintenance after very large documents takes ~1 s against Tantivy's ~5 ms.
- Retained disk is 1.33× Tantivy's; bodies are compressed per document for
  read speed, and the gram file adds 7%.
- A single update becomes visible in ~27 ms without the light WAL (SQLite
  2.3 ms); the light WAL layer stays opt-in.
- The table above was measured before the two memory fixes; a later run
  with RAM per phase and every query faster than both other engines is in
  [THREE-ENGINE-RAM-50K-20261203.md](THREE-ENGINE-RAM-50K-20261203.md).
- Maintenance after a 32 MiB document still holds its stored bytes once
  (~34 MiB); reading large bodies in pieces is planned.
- Mapped reads raise the process working set (77 MiB against 50 MiB after the
  query matrix) with clean, file-backed pages; private commit is unchanged.
- Not measured for 0.3.0: cold cache, concurrent load, Linux, more than 50k
  documents, substring matching against the other engines.

[Validation record](VALIDATION-0.3.0.md) · [API map](API-MAP.md) ·
[Paths](PATHS.md) · [Version map](VERSIONING.md)
