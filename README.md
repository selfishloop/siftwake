<div align="center">
  <img src="assets/readme/hero-0.4.0-beta.2.svg" alt="Siftwake: an embedded document database with full-text search, written in Rust. The query kitap finds kitaplarımızdan; first page 2.3× faster than Tantivy; 14× less memory on a 32 MiB commit; about 1 MiB idle." width="100%" />

  <p>
    <a href="https://github.com/selfishloop/siftwake/releases/tag/v0.3.6"><img src="https://img.shields.io/badge/version-0.3.6-1d6ff2?style=flat-square" alt="Version 0.3.6" /></a>
    <img src="https://img.shields.io/badge/rust-1.89%2B-f97316?style=flat-square&logo=rust&logoColor=white" alt="Rust 1.89+" />
    <a href="capi/README.md"><img src="https://img.shields.io/badge/C%20ABI-Windows%20x64-0b1f44?style=flat-square" alt="C ABI for Windows x64" /></a>
    <img src="https://img.shields.io/badge/dependencies-no%20DB%20or%20search%20engine-10b981?style=flat-square" alt="No embedded database or search engine" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-6366f1?style=flat-square" alt="MIT License" /></a>
  </p>

  <p>
    <a href="#quick-start">Quick start</a> ·
    <a href="#benchmarks">Benchmarks</a> ·
    <a href="docs/API.md">Rust API</a> ·
    <a href="capi/README.md">C ABI</a> ·
    <a href="docs/README.md">Docs</a> ·
    <a href="docs/RELEASE-0.3.6.md">Release notes</a>
  </p>
</div>

<br />

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/benchmark-dark-0.4.0-beta.2.svg">
    <img src="assets/readme/benchmark-light-0.4.0-beta.2.svg" alt="Benchmark: first 50 results over 41 queries — Siftwake 0.4.0-beta.2 20.7 ms, Tantivy 47.8 ms, SQLite FTS5 68.2 ms; committing a 32 MiB document — Siftwake 18.2–18.3 MiB, Tantivy 249.8–250.5 MiB, SQLite 141.3–142.0 MiB; disk after maintenance — Siftwake 132.7–134.1 MB, Tantivy 128.4 MB, SQLite 223.3 MB" width="920" />
  </picture>
</div>

> [!IMPORTANT]
> The current stable release is **0.3.6** ([notes](docs/RELEASE-0.3.6.md)). It is
> pre-1.0: APIs and the on-disk format may still change between releases.
> Back up the database folder before upgrading.
>
> **0.4.0-beta.3** ([notes](https://github.com/selfishloop/siftwake/blob/v0.4.0-beta.3/docs/RELEASE-0.4.0-beta.3.md)) is the newest
> pre-release: relevance ranking, smaller files, faster loads and commits of
> any size. **The measurements on this page are of 0.4.0-beta.2**; those of
> 0.4.0 follow with it.

---

## Why Siftwake?

Most applications that need search either ship a server next to them or glue
a key-value store to a separate search library and keep the two in sync.
**Siftwake** is one library: it stores your documents and searches them, in
your process, with one durable commit path. Writes stay atomic, readers keep
a consistent snapshot while maintenance runs in the background, and the
memory it holds stays small.

| At a glance (50,000 Turkish Wikipedia documents, warm cache) | Siftwake 0.4.0-beta.2 |
| --- | --- |
| **First page, 41 queries** (sum of medians) | `20.7 ms` · Tantivy 47.8 ms · SQLite FTS5 68.2 ms |
| **Best matches first, 600 queries** (median, with documents) | `0.11 ms` · Tantivy 0.21 ms |
| **Load and maintenance** | `12.2–12.3 s` · Tantivy 19.6 s · SQLite FTS5 19.4–19.7 s |
| **Peak memory while ingesting** (private commit) | `26.6–29.7 MiB` |
| **Idle after open** (private commit) | `1.2–1.3 MiB` |
| **Committing a 32 MiB document** (engine's share) | `18.2–18.3 MiB` |
| **Disk after maintenance**, substring index included | `132.7–134.1 MB` |

---

## What's new in the 0.4.0 betas

- **Best matches first** (beta 1). `Sort::Relevance` ranks by BM25: rare
  terms, frequent use, short documents and titles count more.
- **Small commits are light by default** (beta 1): one synced append to the
  log, searchable at once and as durable as before.
- **Commits of any size** (beta 2). 1 million generated documents in one
  commit: 48 s with a peak of 92 MB; it is there whole or not at all.
- **Smaller files** (beta 2): 1,120 MB instead of about 1,415 MB for 1
  million generated documents.
- **Faster loads and searches** (beta 2): on the same Windows machine 50,000
  documents load in 12.2–12.3 s, 15.2–15.5 s with 0.3.6.
- **Few open files** (beta 3): on Linux 1 million documents open and search with
  a limit of 64 open files.
- **Faster counts and shorter maintenance** (beta 3): the number of results of
  a very common word in 4.6 instead of 7.7 ms at 1 million documents;
  maintenance with nothing to do in 41 instead of 247 ms.
- **One file for everything, on request** (beta 3): `merge_all` turns the 17
  files of 1 million documents into one in about 20 s; a program that only
  searches then holds 5.8 instead of 14 MB of private memory (Linux).

Release notes: [0.4.0-beta.3](https://github.com/selfishloop/siftwake/blob/v0.4.0-beta.3/docs/RELEASE-0.4.0-beta.3.md) ·
[0.4.0-beta.2](https://github.com/selfishloop/siftwake/blob/v0.4.0-beta.2/docs/RELEASE-0.4.0-beta.2.md) ·
[0.4.0-beta.1](https://github.com/selfishloop/siftwake/blob/v0.4.0-beta.2/docs/RELEASE-0.4.0-beta.1.md).

Earlier: [0.3.6](docs/RELEASE-0.3.6.md) steadier writes, less memory while
open · [0.3.5](docs/RELEASE-0.3.5.md) shorter pauses and faster small
commits · [0.3.4](docs/RELEASE-0.3.4.md) backup, full check and recovery ·
[0.3.3](docs/RELEASE-0.3.3.md) faster search while writing.

---

## Key features

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/features-dark-0.4.0-beta.2.svg">
  <img src="assets/readme/features-light-0.4.0-beta.2.svg" alt="Search as you type, Turkish-aware folding, fast first pages, atomic crash-safe commits, snapshot readers, small memory" width="100%" />
</picture>

<details>
<summary><strong>Feature details</strong></summary>

### Search
- **Search as you type.** Word-start matching by default: `kitap` finds
  *kitaplarımızdan*, `ankara` finds *Ankara'nın*. Whole-word and substring
  matching are one option away.
- **Unicode and Turkish folding built in.** Lowercase plus `İ/ı → i`,
  `ş → s`, `ğ → g`, … on both documents and queries.
- **Fast first pages.** A first page returns as soon as it is full, with a
  proved lower bound on the total ("50+"). Exact counts, key order or an
  integer field such as `mtime`, and cancellation are part of the query.
- **Best matches first** (0.4.0 beta): BM25 ranking over title and text, also
  for terms that match only the start of a word.
- **Filters and links.** Exact JSON field values, integer ranges and reverse
  links, with whole documents or keys only in the results.

### Storage
- **Atomic, durable writes.** A commit of any number of puts and deletes
  is there whole or not at all, with optional "missing" or version guards.
- **Consistent readers.** Snapshots keep a committed view while new commits
  and background maintenance continue.
- **Crash-safe by construction.** Checksummed source records, WAL replay and
  immutable runs. Indexes are derived from those sources, and an intact
  index never vouches for a damaged source.
- **Small memory footprint.** About 30 MiB peak while ingesting 50,000
  documents, about 1 MiB idle, about 18 MiB to commit a 32 MiB document
  (the largest allowed).

### Integration
- **Rust library** with a small API: `Database::open`, `commit`, `search` and
  `snapshot_reader` for consistent reads.
- **C ABI for Windows x64** (C and .NET P/Invoke) with host-driven
  maintenance ticks: [`capi`](capi/README.md).
- **JSON Lines command line** for other processes and quick experiments.

</details>

The storage engine, WAL, recovery and indexes are implemented in this
repository. No other database or search engine is embedded.

---

## Quick start

Add the dependency (Rust 1.89 or newer):

```toml
[dependencies]
siftwake = { git = "https://github.com/selfishloop/siftwake", tag = "v0.3.6" }
# or the pre-release: tag = "v0.4.0-beta.3"
```

Store a document and search it:

```rust
use siftwake::{Database, Document, Guard, Key, Mutation, Query};

fn main() -> siftwake::Result<()> {
    let mut db = Database::open("data/notes")?;
    db.commit([Mutation::Put {
        document: Document {
            key: Key::new("shared", "notes", "kickoff"),
            title: "Kickoff notes".into(),
            text: "Ankara'nın kitaplarımızdan seçtiği raporlar".into(),
            fields: Default::default(),
            links: vec![],
        },
        guard: Guard::Missing,
    }])?;

    let mut query = Query::new("shared");
    query.text = "kitap ankara".into(); // every term must match a word start
    for hit in db.search(&query)?.hits {
        println!("{} v{}", hit.key.id, hit.version); // kickoff v1
    }
    Ok(())
}
```

### Command line

The `siftwake` binary speaks JSON Lines on standard input, one request per
line:

```powershell
cargo build --release --bin siftwake
.\target\release\siftwake.exe data/notes --stdio
```

```json
{"op":"commit","mutations":[{"op":"put","guard":{"kind":"missing"},"document":{"key":{"scope":"shared","collection":"notes","id":"kickoff"},"title":"Kickoff notes","text":"Ankara'nın kitaplarımızdan seçtiği raporlar","fields":{},"links":[]}}]}
{"op":"search","query":{"scope":"shared","text":"kitap ankara","limit":10}}
```

A C ABI for Windows x64 (C and .NET P/Invoke) lives in [`capi`](capi/README.md).

## Searching

Terms separated by spaces are combined with AND; each term may match the
title or the text. A word is a run of letters and digits; punctuation and
apostrophes are boundaries.

| `Match` | A term matches | Example |
| --- | --- | --- |
| `Prefix` (default) | the start of a word | `kitap` → *kitaplarımızdan* |
| `Word` | a whole word | `kartal` → *(kartal),* but not *kartallar* |
| `Substring` | anywhere, inside words too | `tal` → *kartal* |

Queries can also filter by exact JSON field values, integer ranges and
reverse links, return whole documents or keys only, and sort by key or by a
declared integer field.

## Benchmarks

Siftwake 0.4.0-beta.2 with its default settings, measured on 25 December 2026.

### 50,000 Wikipedia documents

Siftwake, Tantivy 0.27.0 and SQLite FTS5 in one session with one harness on
the same 50,000 Turkish Wikipedia documents, 500 per commit, warm cache, two
blocks per engine (the second in reverse order), on a cloud machine with
Windows Server 2022 and 4 logical processors. Results are in key order, not
ranked. Every result page of every engine was checked against an independent
model.

| | Siftwake 0.4.0-beta.2 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | **20.7 ms** | 47.8 ms | 68.2 ms |
| 41 queries, exact count + 50 results | **22.1 ms** | 50.1 ms | 104.0 ms |
| Same as the first row, with 2–32 MiB documents in the results | **444 ms** | 1,422 ms | 1,298 ms |
| Whole-word matching, first 50 results ¹ | **16.5 ms** | 39.9 ms | 39.4 ms |
| Load + maintenance | **12.2–12.3 s** | 19.6 s | 19.4–19.7 s |
| Commit of 500 documents (p50) | **105–108 ms** | 187–191 ms | 171 ms |
| Disk after maintenance | 132.7–134.1 MB | **128.4 MB** | 223.3 MB |
| Open to first result (p50) | 6.4 ms | 5.7 ms | **5.3 ms** |
| Single update until searchable (p50) | 5.8 ms ² | 107.3 ms | **5.4 ms** |
| Maintenance after 2–32 MiB documents | 755–767 ms | **4 ms** ³ | 1,089–1,098 ms |

Memory, private commit of the benchmark process (MiB):

| | Siftwake 0.4.0-beta.2 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Peak while loading 50,000 documents | 26.6–29.7 | 43.0–43.8 | **17.7–17.8** |
| Idle after open | 1.2–1.3 | 1.0 | **0.7** |
| After the 41-query run | **47.5–48.1** | 52.6–53.8 | 48.7–49.1 |
| Committing an 8 MiB document (engine's share) | **14.3–14.7** | 78.3–78.4 | 45.8–45.9 |
| Committing a 32 MiB document (engine's share) | **18.2–18.3** | 249.8–250.5 | 141.3–142.0 |
| Maintenance after 2–32 MiB documents: peak | 9.6 | 3.4–3.5 | **3.4** |

- Siftwake returned the first page fastest, or level with the fastest, in all
  41 queries, with word-start and with whole-word matching.
- Compare engines within one session only; other pages and earlier releases
  were measured on other machines or days.
- ¹ Measured with direct commits (`streamed_wal_layer: false`), ² 57.9 ms with
  them. The setting concerns small commits.
- ³ Tantivy had no merge left to run at this step; SQLite runs `optimize`.
- Siftwake also keeps a substring index (trigrams over its dictionary words),
  so the same database answers substring queries; the Tantivy and SQLite
  indexes in this run hold words only.
- Memory figures include the harness's own share. The engine's share of a
  commit is its peak minus the memory after the document was built.
  Cold-cache performance was not measured.

[Full report](https://github.com/selfishloop/siftwake/blob/v0.4.0-beta.2/docs/THREE-ENGINE-50K-20261225.md) ·
[Raw logs](https://github.com/selfishloop/siftwake/tree/v0.4.0-beta.2/docs/benchmarks/three-engine-20261225)

### Best matches first

600 random queries of one to three terms on the same 50,000 documents, first
10 by BM25, Linux, 4 CPU cores, warm cache, median. Tantivy searches whole
words in all three rows.

| | Siftwake 0.4.0-beta.2 | Tantivy 0.27.0 | Siftwake faster in |
| --- | ---: | ---: | ---: |
| Whole words, with documents | **0.11 ms** | 0.21 ms | 583 of 600 |
| Words that start with the term, with documents | **0.15 ms** | 0.21 ms | 370 of 600 |
| Whole words, keys only | 0.04 ms | **0.03 ms** | 180 of 600 |

Tantivy is faster for word starts with three terms (0.25 against 0.29 ms) and
with terms taken from titles (0.10 against 0.15 ms).
[Raw data](https://github.com/selfishloop/siftwake/tree/v0.4.0-beta.2/docs/benchmarks/beta2-20261225/mixed-600)

### 1 million documents

Linux, 4 CPU cores, generated documents of about 1,000 bytes, 1,000 per
commit, one run per engine, one after another on one machine, warm cache.
Searches return keys, not documents, and are not ranked; they are medians for
the first 50 results unless a row says otherwise.

| | Siftwake 0.4.0-beta.2 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Load | **94 s** | 114 s | 224 s |
| Maintenance after the load | **6 s** | 40 s | 13 s |
| Longest commit | **0.20 s** | 0.43 s | 0.86 s |
| Peak resident memory during the load | 101 MB | 261 MB | **50 MB** |
| Disk after maintenance | 1,120 MB | **1,035 MB** | 1,979 MB |
| First 100 results, a word in half of the documents | 1.2 ms | 11.9 ms | **0.02 ms** |
| Newest first, a word in 1,000 documents | **0.5 ms** | 6.3 ms | 0.9 ms |
| Newest first, a word in half of the documents | **2.2 ms** | 13.6 ms | 967 ms |
| Exact count, a word in 1,000 documents | 0.16 ms | 6.1 ms | **0.07 ms** |
| Exact count, a word in half of the documents | **7.7 ms** | 8.9 ms | 24.8 ms |
| Start of a word, in half of the documents | **1.6 ms** | 12.7 ms | 16.1 ms |

SQLite is also faster for words in few documents, and Tantivy when only one
result is asked for and the word is common. Raw data:
[scale.jsonl](https://github.com/selfishloop/siftwake/blob/v0.4.0-beta.2/docs/benchmarks/suite/20261225-1520-f7954ccd/default/scale.jsonl).

<details>
<summary>Per-query results, 50,000 documents — first 50 results, median in milliseconds</summary>

| Query | Siftwake | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| olduğu | **0.64** | 1.38 | 2.83 |
| büyük | **0.75** | 1.68 | 3.18 |
| ayrıca | **0.61** | 1.28 | 2.47 |
| arasında | **0.62** | 1.43 | 2.75 |
| birlikte | **0.68** | 1.75 | 2.38 |
| sanat | **0.69** | 1.62 | 2.43 |
| görenler | **0.40** | 0.93 | 1.11 |
| millî | **0.49** | 0.98 | 1.41 |
| ikinci | **0.67** | 1.54 | 2.38 |
| toplam | **0.68** | 1.62 | 2.14 |
| isimli | **0.58** | 1.31 | 1.70 |
| öldürür | **0.67** | 1.70 | 1.76 |
| ölümü | **0.60** | 1.40 | 1.86 |
| akarsu | **0.51** | 1.14 | 1.16 |
| demokratik | **0.50** | 1.01 | 1.09 |
| çalışmalarıyla | **0.58** | 1.46 | 1.45 |
| üreticisi | **0.47** | 1.35 | 1.02 |
| joseph | **0.55** | 1.11 | 1.28 |
| leyla | **0.50** | 1.38 | 0.98 |
| protest | **0.75** | 1.85 | 1.98 |
| furlong | **0.08** | 0.09 | 0.10 |
| korkaklığa | **0.10** | 0.20 | 0.21 |
| ormanların | **0.64** | 1.59 | 1.59 |
| yanıklarda | **0.10** | 0.19 | 0.19 |
| külliyatı | **0.45** | 1.08 | 1.13 |
| timmy | **0.23** | 0.44 | 0.36 |
| yüklük | **0.13** | 0.23 | 0.25 |
| ilçesine köyleri | **0.39** | 0.60 | 0.91 |
| geldiği buldu | **1.27** | 3.36 | 3.95 |
| chicago studio | **0.63** | 1.22 | 1.48 |
| kısım dişli | **0.41** | 0.88 | 1.14 |
| güzeli zafer | **0.37** | 0.62 | 0.84 |
| İnternetten hazinem | 0.06 | **0.05** | 0.06 |
| oyuncudur atlanta | **0.19** | 0.36 | 0.39 |
| kendisine çıkacağını | **0.39** | 0.85 | 1.11 |
| ve | **1.53** | 3.80 | 11.37 |
| if | **0.71** | 1.83 | 2.20 |
| id | **0.80** | 1.97 | 3.04 |
| zx | **0.24** | 0.44 | 0.40 |
| qzxkvwnever | **0.03** | **0.03** | 0.04 |
| transubstantiationz | **0.02** | 0.03 | 0.03 |

</details>

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/architecture-dark-0.4.0-beta.2.svg">
  <img src="assets/readme/architecture-light-0.4.0-beta.2.svg" alt="Write path: your app commits one synced WAL frame, which becomes an immutable run (LZ4 documents, word dictionary, field postings); background maintenance merges runs, builds the gram index and order caches and reclaims old revisions. Read path: search and snapshot readers read a consistent snapshot of the published runs, verified on open and as they are read." width="100%" />
</picture>

Each commit is written to a checksummed write-ahead log and then to an
immutable run: the documents (compressed one by one with LZ4) plus their indexes
(field postings and a sorted word dictionary). Maintenance adds a gram file
for substring queries and per-field order caches. Background maintenance merges
small runs and reclaims replaced revisions while readers keep their snapshot
of the published runs. On open, Siftwake checks each run against a seal
written by an earlier full verification (or verifies it fully when the seal
is missing), replays the WAL, and verifies index blocks and documents as they
are read. `Check::Strict` verifies everything before `open` returns.
Maintenance verifies the files written since it last ran, not the older ones.
To find damage in old documents that nothing reads, run a full check from time
to time: `check_now`, or `start_check` for one in the background.

The application supplies extracted UTF-8 text (not raw PDF or DOCX bytes),
file watching and access control; `scope` is a data partition chosen by the
application.

## Status

Known limits of 0.4.0-beta.3 (for the stable version see the
[0.3.6 notes](docs/RELEASE-0.3.6.md#known-limits)):

- On Windows a single commit can still take 150–500 ms under steady updates,
  once 873 ms.
- Loading needs a limit of more than 64 open files on Linux; 128 are enough
  for 300,000 documents. 10 million documents were not tried.
- After `merge_all` the space of documents replaced or deleted later in the
  large file returns only with the next call.
- Relevance with substring matching is slow for three or more very common
  pieces: 10–55 ms on 50,000 documents.
- Maintenance after very large documents takes ~0.3 s against Tantivy's ~4 ms.
- The disk footprint is 1.03–1.04× Tantivy's word index (132.7–134.1 against
  128.4 MB), with the substring index included.
- On Linux only the search files are memory-mapped, not the documents.
- Substring search slows down while commits pile up without maintenance, and
  can stay at 8–12 ms instead of about 1 ms after scattered deletes of many
  documents.
- Open index files are protected against other writers on Windows only.
- One process owns a database directory; other processes use the JSON Lines
  interface of that process.

## Documentation

- [Getting started](docs/GETTING-STARTED.md): build, test and first use
- [Rust API](docs/API.md) and [CLI](docs/CLI.md)
- [Engine contracts](docs/ENGINE.md) and [limits](docs/ENGINE.md#limits)
- [Performance](docs/PERFORMANCE.md) and [release notes](docs/RELEASE-0.3.6.md)
- [Documentation index](docs/README.md) · [Brand guide](docs/BRAND.md)

Contributors: run `cargo fmt --check`, `cargo clippy --all-targets -- -D
warnings` and `cargo test --lib --tests`, and read [AGENTS.md](AGENTS.md)
before running corpus or performance tooling.

## License

MIT, see [LICENSE](LICENSE). The logo typography and its font license are
described in the [brand assets](assets/brand/README.md).
