<div align="center">
  <img src="assets/readme/hero.svg" alt="Siftwake: an embedded document database with full-text search, written in Rust. The query kitap finds kitaplarımızdan; first page 1.85× faster than Tantivy; 14× less memory on a 32 MiB commit; about 1 MiB idle." width="100%" />

  <p>
    <a href="https://github.com/selfishloop/siftwake/releases/tag/v0.3.2"><img src="https://img.shields.io/badge/version-0.3.2-1d6ff2?style=flat-square" alt="Version 0.3.2" /></a>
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
    <a href="docs/RELEASE-0.3.2.md">Release notes</a>
  </p>
</div>

<br />

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/benchmark-dark.svg">
    <img src="assets/readme/benchmark-light.svg" alt="Benchmark: first 50 results over 41 queries — Siftwake 28.3 ms, Tantivy 52.4 ms, SQLite FTS5 86.9 ms; committing a 32 MiB document — Siftwake 17.7–18.6 MiB, Tantivy 250.0–250.2 MiB, SQLite 140.9–141.4 MiB; disk after maintenance — Siftwake 134.0 MB, Tantivy 127.6–128.4 MB, SQLite 223.3 MB" width="920" />
  </picture>
</div>

> [!IMPORTANT]
> **Upgrading from 0.3.1:** stop writing and back up the whole database
> folder first. After 0.3.2 maintenance has run, 0.3.1 can no longer open
> the database, even though the C ABI version is unchanged
> ([details](docs/RELEASE-0.3.2.md#compatibility)).
>
> 0.3.2 is a pre-1.0 release: APIs and the on-disk format may still change,
> with version checks and compatibility tests for every format change.

---

## Why Siftwake?

Most applications that need search either ship a server next to them or glue
a key-value store to a separate search library and keep the two in sync.
**Siftwake** is one library: it stores your documents and searches them, in
your process, with one durable commit path. Writes stay atomic, readers keep
a consistent snapshot while maintenance runs in the background, and the
memory it holds stays small.

| At a glance (50,000 Turkish Wikipedia documents, warm cache) | Siftwake 0.3.2 |
| --- | --- |
| **First page, 41 queries** (sum of medians) | `28.3 ms` · Tantivy 52.4 ms · SQLite FTS5 86.9 ms |
| **Commit of 500 documents** (p50) | `72–86 ms` |
| **Peak memory while ingesting** (private commit) | `22.0–25.2 MiB` |
| **Idle after open** (private commit) | `1.2–1.4 MiB` |
| **Committing a 32 MiB document** (engine's share) | `17.7–18.6 MiB` |
| **Disk after maintenance**, substring index included | `134.0 MB` |

---

## Key features

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/features-dark.svg">
  <img src="assets/readme/features-light.svg" alt="Search as you type, Turkish-aware folding, fast first pages, atomic crash-safe commits, snapshot readers, small memory" width="100%" />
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
- **Atomic, durable writes.** Each commit is one synced WAL frame with up to
  10,000 puts and deletes, with optional "missing" or version guards.
- **Consistent readers.** Snapshots keep a committed view while new commits
  and background maintenance continue.
- **Crash-safe by construction.** Checksummed source records, WAL replay and
  immutable runs. Indexes are derived from those sources, and an intact
  index never vouches for a damaged source.
- **Small memory footprint.** About 25 MiB peak while ingesting 50,000
  documents, about 1 MiB idle, about 18 MiB to commit a 32 MiB document
  (the largest allowed; 33 MiB in 0.3.1).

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
siftwake = { git = "https://github.com/selfishloop/siftwake", tag = "v0.3.2" }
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

Siftwake 0.3.2, Tantivy 0.27.0 and SQLite FTS5, measured in one session with
one harness on the same 50,000 Turkish Wikipedia documents, 500 documents per
commit, warm cache, two blocks per engine (the second in reverse order).
Every result page of every engine was checked against an independent model.

| | Siftwake 0.3.2 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | **28.3 ms** | 52.4 ms | 86.9 ms |
| 41 queries, exact count + 50 results | **33.9 ms** | 57.2 ms | 131.2 ms |
| Same, with 2–32 MiB documents in the results | **306 ms** | 1,081 ms | 1,238 ms |
| Whole-word matching, first 50 results | **20.8 ms** | 42.1 ms | 40.7 ms |
| Ingest + maintenance, four runs | 12.0–13.6 s | 12.8–13.4 s | 10.8–15.7 s |
| Commit of 500 documents (p50) | **72–86 ms** | 123–129 ms | 89–136 ms |
| Disk after maintenance | 134.0 MB | **127.6–128.4 MB** | 223.3 MB |
| Open to first result (p50) | 7.8–8.6 ms | 12.1 ms | **4.0–7.5 ms** |
| Single update until searchable (p50) | 27.7–30.4 ms, 2.4 ms with the light WAL | 43.3–47.4 ms | **2.2–2.7 ms** |
| Maintenance after 2–32 MiB documents | 1,356–1,465 ms | **7.8–8.1 ms** ¹ | 681–1,037 ms |

Memory, private commit of the benchmark process (MiB):

| | Siftwake 0.3.2 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Peak while ingesting 50,000 documents | 22.0–25.2 | 45.8–48.1 | **17.8–17.9** |
| Idle after open | 1.2–1.4 | 1.0 | **0.8** |
| After the 41-query run | **45.9–47.9** | 52.3–53.1 | 47.0–48.9 |
| Committing an 8 MiB document (engine's share) | **10.5–10.7** | 77.1–78.2 | 45.7–45.8 |
| Committing a 32 MiB document (engine's share) | **17.7–18.6** | 250.0–250.2 | 140.9–141.4 |
| Maintenance after 2–32 MiB documents: peak | 5.1–5.3 | 3.5 | **3.4–3.5** |

- Siftwake returned the fastest first page in all 41 queries, with word-start
  and with whole-word matching.
- All three engines ran 1.1–1.5× slower than in the 3 December session on
  this machine (0.3.0: 19.4 / 34.6 / 64.9 ms). Compare engines within one
  session, not across sessions.
- Compared with 0.3.0: disk 169.6 → 134.0 MB, a 32 MiB commit 33 → 18 MiB,
  maintenance after large documents 34.8 → 5.3 MiB peak.
- ¹ Tantivy had no merge left to run at this step; SQLite runs `optimize`.
- Siftwake also keeps a substring index (trigrams over its dictionary words),
  so the same database answers substring queries; the Tantivy and SQLite
  indexes in this run hold words only. Substring against Tantivy's trigram
  index, 0.3.1: first page 119–180 ms against 2,753–3,621 ms
  ([report](docs/CAPI-50K-20261205.md)).
- Memory figures include the harness's own share. The engine's share of a
  commit is its peak minus the memory after the document was built.
  Cold-cache, concurrent-load and Linux performance were not measured.

[Full report](docs/THREE-ENGINE-50K-20261215.md) ·
[Raw logs](docs/benchmarks/three-engine-20261215/)

<details>
<summary>Per-query results — first 50 results, median in milliseconds</summary>

| Query | Siftwake | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| olduğu | **1.30** | 1.49 | 3.76 |
| büyük | **1.20** | 1.73 | 4.14 |
| ayrıca | **0.99** | 1.26 | 3.27 |
| arasında | **1.11** | 1.52 | 3.72 |
| birlikte | **0.99** | 1.70 | 3.06 |
| sanat | **1.11** | 1.61 | 2.84 |
| görenler | **0.52** | 0.94 | 1.40 |
| millî | **0.70** | 1.23 | 1.86 |
| ikinci | **0.96** | 1.80 | 3.06 |
| toplam | **0.90** | 1.67 | 2.51 |
| isimli | **0.80** | 1.63 | 2.01 |
| öldürür | **0.95** | 2.09 | 2.23 |
| ölümü | **0.79** | 1.55 | 2.10 |
| akarsu | **0.74** | 1.48 | 1.58 |
| demokratik | **0.63** | 1.28 | 1.43 |
| çalışmalarıyla | **0.78** | 1.81 | 1.73 |
| üreticisi | **0.60** | 1.29 | 1.26 |
| joseph | **0.73** | 1.48 | 1.61 |
| leyla | **0.66** | 1.33 | 1.37 |
| protest | **0.91** | 2.10 | 2.34 |
| furlong | **0.09** | 0.12 | 0.23 |
| korkaklığa | **0.13** | 0.22 | 0.30 |
| ormanların | **0.89** | 1.94 | 1.91 |
| yanıklarda | **0.12** | 0.20 | 0.30 |
| külliyatı | **0.63** | 1.14 | 1.42 |
| timmy | **0.29** | 0.44 | 0.53 |
| yüklük | **0.17** | 0.26 | 0.35 |
| ilçesine köyleri | **0.53** | 0.81 | 1.30 |
| geldiği buldu | **1.59** | 3.71 | 4.56 |
| chicago studio | **0.76** | 1.36 | 1.91 |
| kısım dişli | **0.53** | 0.92 | 1.42 |
| güzeli zafer | **0.46** | 0.68 | 1.17 |
| İnternetten hazinem | **0.08** | **0.08** | 0.10 |
| oyuncudur atlanta | **0.22** | 0.34 | 0.61 |
| kendisine çıkacağını | **0.50** | 0.91 | 1.60 |
| ve | **1.30** | 3.98 | 15.03 |
| if | **1.01** | 1.80 | 2.42 |
| id | **1.24** | 1.99 | 3.62 |
| zx | **0.32** | 0.46 | 0.69 |
| qzxkvwnever | **0.03** | 0.04 | 0.05 |
| transubstantiationz | **0.02** | 0.04 | 0.05 |

</details>

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/architecture-dark.svg">
  <img src="assets/readme/architecture-light.svg" alt="Write path: your app commits one synced WAL frame, which becomes an immutable run (LZ4 documents, word dictionary, field postings); background maintenance merges runs, builds the gram index and order caches and reclaims old revisions. Read path: search and snapshot readers read a consistent snapshot of the published runs, verified on open and as they are read." width="100%" />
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

Known limits of 0.3.2:

- Maintenance after very large documents takes ~1.4 s against Tantivy's ~8 ms.
- The disk footprint is 1.05× Tantivy's word index (134.0 against 127.6 MB),
  with the substring index included.
- Mapped reads (fewer system calls) are used on Windows only.
- Substring queries through the C ABI lost 5–8% with the new word dictionary
  format; to be fixed.
- The light WAL layer for very fast single updates is opt-in.
- One process owns a database directory; other processes use the JSON Lines
  interface of that process.

## Documentation

- [Getting started](docs/GETTING-STARTED.md): build, test and first use
- [Rust API](docs/API.md) and [CLI](docs/CLI.md)
- [Engine contracts](docs/ENGINE.md) and [limits](docs/ENGINE.md#limits)
- [Performance](docs/PERFORMANCE.md) and [release notes](docs/RELEASE-0.3.2.md)
- [Documentation index](docs/README.md) · [Brand guide](docs/BRAND.md)

Contributors: run `cargo fmt --check`, `cargo clippy --all-targets -- -D
warnings` and `cargo test --lib --tests`, and read [AGENTS.md](AGENTS.md)
before running corpus or performance tooling.

## License

MIT, see [LICENSE](LICENSE). The logo typography and its font license are
described in the [brand assets](assets/brand/README.md).
