# Siftwake 0.3.2

A storage and memory release on top of 0.3.1. Releases before 1.0 may still
change the API and the format.

- The Rust API gains `commit_borrowed`; nothing was removed.
- The C ABI surface is unchanged (`sw_abi_version` returns 2).
- Runs written by maintenance and the word dictionary have new formats (see
  [Compatibility](#compatibility)).

> **Before you upgrade: stop writing and back up the whole database
> folder.** 0.3.2 opens 0.3.1 databases, but its maintenance (background,
> `maintain_idle` or C ABI `sw_tick`) rewrites runs in a new format
> (`FDBLOG05`). After that, 0.3.1 refuses to open the database
> (`Corrupt: unsupported file format`), and putting the old DLL or binary
> back does not help, although the C ABI version is still 2. To go back to
> 0.3.1, restore the backup; commits made with 0.3.2 since then are lost.
> Close the database (or stop the process) before copying the folder.

## Highlights

Three engines, one session, 50k Turkish Wikipedia documents, warm cache,
every page checked against an independent model
([report](THREE-ENGINE-50K-20261215.md)):

| | Siftwake 0.3.2 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | **28.3 ms** | 52.4 ms | 86.9 ms |
| Whole-word matching, first 50 results | **20.8 ms** | 42.1 ms | 40.7 ms |
| Disk after maintenance | 134.0 MB | **127.6–128.4 MB** | 223.3 MB |
| Peak private commit, 50k ingest | 22.0–25.2 MiB | 45.8–48.1 MiB | **17.8–17.9 MiB** |
| Committing a 32 MiB document (engine's share) | **17.7–18.6 MiB** | 250.0–250.2 MiB | 140.9–141.4 MiB |

Siftwake returned the fastest first page in 41 of 41 queries. All engines ran
slower on this machine than in the 0.3.0 session; compare within a session.

- **Smaller disk: 169.6 → 134.0 MB at 50k documents.**
  - Maintenance compresses document bodies with one payload dictionary
    shared by the database's runs (`FDBLOG05`, `OFZ2` payloads). Each document
    is still decoded on its own. Merges copy bytes encoded with that
    dictionary as they are.
  - Siftwake has its own LZ4 compressor and decoder with dictionary support,
    and decodes without copying. Bodies written by commits (`OFZ1`) still
    use `lz4_flex`.
  - The word dictionary (`words.idx`, SWWRD005) stores words front-coded in
    blocks of 16, with document lists in their own section: 31.1 → 23.8 MB.
- **Less memory for large documents.**
  - Maintenance reads documents above 256 KiB in 64 KiB pieces. Peak private
    commit after 2–32 MiB documents: 34.5 → 6.2 MiB (C ABI `tick`: 34.2 →
    7.4 MiB).
  - Large documents are written to the stage, indexed and copied into their
    run in pieces. Committing a 32 MiB document costs 18.3 MiB on top of the
    document (33 MiB in 0.3.1). Through the C ABI it costs 18.7 MiB (65 MiB in
    0.3.1): the DLL commits straight from the caller's packet.
  - The word table now spills in the middle of a document too. A 32 MiB
    document of almost only distinct words peaked at +239 MiB of heap before
    this change and +16 MiB after it.
- **Sorted search by `mtime`.**
  - Candidates are ranked as (rank, slot) from the order cache. Documents are
    read and verified only when they reach the page.
  - C ABI, 41 queries, mtime descending:

    | Matching | 0.3.1 | 0.3.2 | Key order |
    | --- | ---: | ---: | ---: |
    | Prefix | 84–97 ms | **14–21 ms** | 8–13 ms |
    | Word | 86–95 ms | **10–15 ms** | 4–6 ms |

## Rust API

`Database::commit_borrowed` takes `MutationRef` items whose `DocumentRef`
borrows the title and text. Guards, limits and the returned sequence are the
same as for `commit` ([API](API.md#updates-and-atomic-batches)).

`diag::payload_recodes` counts how maintenance wrote each document:
byte copies, first encodings with the dictionary, and re-encodings from
another dictionary.

## Compatibility

- **0.3.1 databases open in 0.3.2.**
  - Commits and the WAL write the same format as before (`FDBLOG04`).
  - The next maintenance rewrites merged runs with the dictionary.
  - Old word dictionaries (SWWRD004) are ignored and rebuilt by maintenance.
    Until then those runs answer word and prefix queries without a
    dictionary, more slowly (not measured).
- **0.3.1 cannot open a database after 0.3.2 maintenance has run on it.**
  0.3.1 does not read `FDBLOG05` runs and fails the open with
  `Corrupt: unsupported file format`. Maintenance may start soon after the
  first 0.3.2 open, so treat the upgrade as one-way and keep a backup of
  the whole folder from before it.
- Word numbers and the gram file (SWGRM001) are unchanged.
- Version and damage tests:
  - a damaged dictionary, or a different dictionary with a valid CRC, is
    `Corrupt`; no document is returned wrong;
  - every cut of a run with a dictionary is refused;
  - a process killed in the middle of a dictionary merge reopens with every
    commit whole;
  - word blocks with valid checksums but damaged contents never panic;
  - SWWRD004 and unknown word dictionary versions are rebuilt.

## Checks

- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`.
- `cargo test --workspace --no-fail-fast`, Windows x64: 367 passed, 0 failed, 27 ignored.
- C ABI tests cover `tick` writing dictionary runs, borrowed commits of large
  documents and every matching mode and order, checked against a model.
- Performance changes were measured through the DLL (`tools/native_capi`)
  as well as the Rust API.

## Known limits

- **Substring queries through the C ABI are 5–8% slower after maintenance**
  than with SWWRD004, and 15% slower before the first maintenance. A word
  block is decoded whole for each candidate word. Rust API queries are within
  noise. To be fixed later.
- Maintenance after 2–32 MiB documents took 1.36–1.47 s in this session
  (0.3.0: 0.98–1.01 s, in a faster session); Tantivy 8 ms. Not separated
  from the machine slowdown yet.
- With the opt-in light WAL layer a 32 MiB commit still costs about 65 MiB.
- A document of almost only distinct words added about 17 MiB to
  maintenance before SWWRD005 (merging its word list); not measured again.
- Not measured: cold cache, concurrent load, Linux (no Linux build yet), more
  than 50k documents.

Reports: [three engines](THREE-ENGINE-50K-20261215.md) ·
[word blocks](WORD-BLOCKS-50K-20261214.md) ·
[payload dictionary](BODY-DICTIONARY-50K-20261213.md) ·
[large commits](BORROWED-COMMIT-50K-20261213.md) ·
[maintenance in pieces](MAINTAIN-STREAM-50K-20261213.md) ·
[mtime order](MTIME-LAZY-50K-20261213.md) ·
[Release notes 0.3.1](RELEASE-0.3.1.md)
