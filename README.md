<div align="center">
  <img src="assets/readme/hero-0.3.6.svg" alt="Siftwake: an embedded document database with full-text search, written in Rust. The query kitap finds kitaplarımızdan; first page 2× faster than Tantivy; 14× less memory on a 32 MiB commit; about 1 MiB idle." width="100%" />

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
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/benchmark-dark-0.3.6.svg">
    <img src="assets/readme/benchmark-light-0.3.6.svg" alt="Benchmark: first 50 results over 41 queries — Siftwake 23.5 ms, Tantivy 47.2 ms, SQLite FTS5 78.7 ms; committing a 32 MiB document — Siftwake 18.2–18.6 MiB, Tantivy 250.0–250.5 MiB, SQLite 141.4 MiB; disk after maintenance — Siftwake 134.0 MB, Tantivy 128.4 MB, SQLite 223.3 MB" width="920" />
  </picture>
</div>

> [!IMPORTANT]
> The current release is **0.3.6** ([notes](docs/RELEASE-0.3.6.md)). It is
> pre-1.0: APIs and the on-disk format may still change between releases.
> Back up the database folder before upgrading.
>
> **0.4.0-beta.2** ([notes](docs/RELEASE-0.4.0-beta.2.md)) is a pre-release:
> relevance ranking, smaller files, faster loads and commits of any size.

---

## Why Siftwake?

Most applications that need search either ship a server next to them or glue
a key-value store to a separate search library and keep the two in sync.
**Siftwake** is one library: it stores your documents and searches them, in
your process, with one durable commit path. Writes stay atomic, readers keep
a consistent snapshot while maintenance runs in the background, and the
memory it holds stays small.

| At a glance (50,000 Turkish Wikipedia documents, warm cache) | Siftwake 0.3.6 |
| --- | --- |
| **First page, 41 queries** (sum of medians) | `23.5 ms` · Tantivy 47.2 ms · SQLite FTS5 78.7 ms |
| **Load and maintenance** | `15.3–15.8 s` · Tantivy 19.3–20.2 s · SQLite FTS5 20.3–20.9 s |
| **Peak memory while ingesting** (private commit) | `24.1–24.3 MiB` |
| **Idle after open** (private commit) | `1.0 MiB` |
| **Committing a 32 MiB document** (engine's share) | `18.2–18.6 MiB` |
| **Disk after maintenance**, substring index included | `134.0 MB` |

---

## What's new in 0.3.6

- **Steadier writes.** Under half an hour of steady load on Linux the longest
  commit takes about 0.1 s; it was up to 2.9 s.
- **Fast range filters.** A word with a range over a number field: 0.1–1.6 ms
  instead of 105–175 ms at 1 million documents. Parts of an id and very short
  substrings are 6 to 170 times faster.
- **Less memory while open**: 7 MB instead of 17 MB at 1 million documents,
  and opening takes 12 ms instead of 655 ms.
- **A damaged document no longer stops a search**: it is left out and
  reported (C ABI version 6).
- **The cost:** newest-first searches for words with 100 to 1,000 results are
  slower (0.4 → 1.5 ms at 1 million documents).

Measured on Linux in the cloud. Full list: [release notes](docs/RELEASE-0.3.6.md).

Earlier: [0.3.5](docs/RELEASE-0.3.5.md) shorter pauses and faster small
commits · [0.3.4](docs/RELEASE-0.3.4.md) backup, full check and recovery ·
[0.3.3](docs/RELEASE-0.3.3.md) faster search while writing.

---

## Key features

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/features-dark-0.3.6.svg">
  <img src="assets/readme/features-light-0.3.6.svg" alt="Search as you type, Turkish-aware folding, fast first pages, atomic crash-safe commits, snapshot readers, small memory" width="100%" />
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
- **Small memory footprint.** About 24 MiB peak while ingesting 50,000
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

### 50,000 Wikipedia documents

Siftwake 0.3.6, Tantivy 0.27.0 and SQLite FTS5, measured on 23 December 2026
in one session with one harness on the same 50,000 Turkish Wikipedia
documents, 500 per commit, warm cache, two blocks per engine (the second in
reverse order), on a cloud machine with Windows Server 2022 and 4 logical
processors. Every result page of every engine was checked against an
independent model.

| | Siftwake 0.3.6 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | **23.5 ms** | 47.2 ms | 78.7 ms |
| 41 queries, exact count + 50 results | **27.9 ms** | 51.6 ms | 117.1 ms |
| Same as the first row, with 2–32 MiB documents in the results | **461 ms** | 1,549 ms | 1,367 ms |
| Whole-word matching, first 50 results | **18.5 ms** | 39.2 ms | 39.9 ms |
| Load + maintenance | **15.3–15.8 s** | 19.3–20.2 s | 20.3–20.9 s |
| Commit of 500 documents (p50) | **107–110 ms** | 182–192 ms | 175–176 ms |
| Disk after maintenance | 134.0 MB | **128.4 MB** | 223.3 MB |
| Open to first result (p50) | 5.5 ms | 5.8 ms | 5.7 ms |
| Single update until searchable (p50) | 59.9 ms, 6.4 ms with the light WAL | 112.8 ms | **5.2 ms** |
| Maintenance after 2–32 MiB documents | 978–979 ms | **4 ms** ¹ | 1,155–1,205 ms |

Memory, private commit of the benchmark process (MiB):

| | Siftwake 0.3.6 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Peak while loading 50,000 documents | 24.1–24.3 | 41.3–42.3 | **17.7** |
| Idle after open | 1.0 | 1.0 | **0.7** |
| After the 41-query run | **47.5–47.6** | 53.4–53.5 | 48.9–49.3 |
| Committing an 8 MiB document (engine's share) | **10.3** | 77.2–77.3 | 45.4–45.8 |
| Committing a 32 MiB document (engine's share) | **18.2–18.6** | 250.0–250.5 | 141.4 |
| Maintenance after 2–32 MiB documents: peak | 6.0 | **3.4–3.5** | **3.4** |

- Siftwake returned the fastest first page in all 41 queries, with word-start
  and with whole-word matching (one word-start query was a near tie with
  Tantivy).
- Compare engines within one session only. Earlier releases were measured on
  another, faster machine, so their times are not comparable with these.
- ¹ Tantivy had no merge left to run at this step; SQLite runs `optimize`.
- Siftwake also keeps a substring index (trigrams over its dictionary words),
  so the same database answers substring queries; the Tantivy and SQLite
  indexes in this run hold words only.
- Memory figures include the harness's own share. The engine's share of a
  commit is its peak minus the memory after the document was built.
  Cold-cache performance was not measured.

[Full report](docs/THREE-ENGINE-50K-20261223.md) ·
[Raw logs](docs/benchmarks/three-engine-20261223/)

### 1 million documents

0.3.6 in the cloud: Linux, 4 CPU cores, generated documents of about 1,000
bytes, 1,000 per commit, one run per engine, warm cache. Searches are medians
for the first 50 results unless a row says otherwise. The engines ran one after another on one machine.

| | Siftwake 0.3.6 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Load | **95 s** | 110 s | 196 s |
| Maintenance after the load | **9 s** | 37 s | 12 s |
| Longest commit | **0.22 s** | 0.42 s | 0.87 s |
| Peak resident memory during the load | 79 MB | 265 MB | **50 MB** |
| Disk after maintenance | 1,367 MB | **1,035 MB** | 1,979 MB |
| First 100 results, a word in half of the documents | 1.0 ms | 9.3 ms | **0.02 ms** |
| Newest first, a word in 1,000 documents | 1.5 ms | 4.7 ms | **0.9 ms** |
| Newest first, a word in half of the documents | **2.4 ms** | 12.5 ms | 945 ms |
| Exact count, a word in 1,000 documents | 0.23 ms | 4.6 ms | **0.06 ms** |
| Exact count, a word in half of the documents | 8.7 ms | **7.2 ms** | 23.2 ms |
| Start of a word, in half of the documents | **1.6 ms** | 11.0 ms | 17.6 ms |

SQLite is also faster for words in few documents, and Tantivy when only one
result is asked for. Raw data:
[scale.jsonl](docs/benchmarks/suite/20261223-1531-6747c56-worktree/default/scale.jsonl).

<details>
<summary>Per-query results, 50,000 documents — first 50 results, median in milliseconds</summary>

| Query | Siftwake | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| olduğu | **1.00** | 1.40 | 3.31 |
| büyük | **1.02** | 1.71 | 3.65 |
| ayrıca | **0.80** | 1.32 | 2.92 |
| arasında | **0.93** | 1.39 | 3.19 |
| birlikte | **0.82** | 1.63 | 2.79 |
| sanat | **0.91** | 1.64 | 2.68 |
| görenler | **0.45** | 0.75 | 1.16 |
| millî | **0.56** | 1.06 | 1.68 |
| ikinci | **0.82** | 1.60 | 2.70 |
| toplam | **0.80** | 1.61 | 2.33 |
| isimli | **0.63** | 1.38 | 1.78 |
| öldürür | **0.75** | 1.70 | 2.17 |
| ölümü | **0.69** | 1.48 | 1.99 |
| akarsu | **0.56** | 1.12 | 1.48 |
| demokratik | **0.55** | 1.09 | 1.36 |
| çalışmalarıyla | **0.63** | 1.39 | 1.70 |
| üreticisi | **0.52** | 1.04 | 1.11 |
| joseph | **0.58** | 1.17 | 1.55 |
| leyla | **0.55** | 0.93 | 1.31 |
| protest | **0.80** | 1.81 | 2.25 |
| furlong | **0.09** | 0.10 | 0.16 |
| korkaklığa | **0.10** | 0.23 | 0.28 |
| ormanların | **0.68** | 1.49 | 1.94 |
| yanıklarda | **0.10** | 0.18 | 0.24 |
| külliyatı | **0.48** | 1.16 | 1.38 |
| timmy | **0.23** | 0.41 | 0.50 |
| yüklük | **0.13** | 0.26 | 0.28 |
| ilçesine köyleri | **0.43** | 0.64 | 1.16 |
| geldiği buldu | **1.38** | 3.35 | 4.27 |
| chicago studio | **0.67** | 1.23 | 1.53 |
| kısım dişli | **0.44** | 0.92 | 1.38 |
| güzeli zafer | **0.39** | 0.62 | 1.13 |
| İnternetten hazinem | 0.05 | 0.05 | 0.10 |
| oyuncudur atlanta | **0.19** | 0.29 | 0.42 |
| kendisine çıkacağını | **0.40** | 0.93 | 1.35 |
| ve | **1.25** | 3.84 | 12.94 |
| if | **0.81** | 1.72 | 2.36 |
| id | **1.06** | 1.98 | 3.40 |
| zx | **0.27** | 0.44 | 0.65 |
| qzxkvwnever | **0.02** | 0.03 | 0.05 |
| transubstantiationz | **0.02** | 0.04 | 0.03 |

</details>

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/architecture-dark-0.3.6.svg">
  <img src="assets/readme/architecture-light-0.3.6.svg" alt="Write path: your app commits one synced WAL frame, which becomes an immutable run (LZ4 documents, word dictionary, field postings); background maintenance merges runs, builds the gram index and order caches and reclaims old revisions. Read path: search and snapshot readers read a consistent snapshot of the published runs, verified on open and as they are read." width="100%" />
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

The application supplies extracted UTF-8 text (not raw PDF or DOCX bytes),
file watching and access control; `scope` is a data partition chosen by the
application.

## Status

Known limits of 0.3.6:

- On Windows a single commit can still take 150–300 ms under steady updates
  ([details](docs/RELEASE-0.3.6.md#known-limits)). On Linux with glibc the
  allocator also keeps more memory under such a load.
- There is no relevance ranking yet; it is planned for 0.4.0.
- Maintenance after very large documents takes ~1 s against Tantivy's ~4 ms.
- The disk footprint is 1.04× Tantivy's word index (134.0 against 128.4 MB),
  with the substring index included.
- Mapped reads (fewer system calls) are used on Windows only.
- Substring search slows down while commits pile up without maintenance, and
  can stay at 8–12 ms instead of about 1 ms after scattered deletes of many
  documents.
- Open index files are protected against other writers on Windows only.
- The light WAL layer for very fast single updates is opt-in.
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
