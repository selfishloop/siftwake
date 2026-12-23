<div align="center">
  <img src="assets/readme/hero.svg" alt="Siftwake: an embedded document database with full-text search, written in Rust. The query kitap finds kitaplarımızdan; first page 1.87× faster than Tantivy; 14× less memory on a 32 MiB commit; about 1 MiB idle." width="100%" />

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
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/benchmark-dark.svg">
    <img src="assets/readme/benchmark-light.svg" alt="Benchmark: first 50 results over 41 queries — Siftwake 19.5 ms, Tantivy 36.4 ms, SQLite FTS5 63.8 ms; committing a 32 MiB document — Siftwake 17.7–18.9 MiB, Tantivy 250.0–250.3 MiB, SQLite 141.0–141.6 MiB; disk after maintenance — Siftwake 134.0 MB, Tantivy 127.6–128.4 MB, SQLite 223.3 MB" width="920" />
  </picture>
</div>

> [!IMPORTANT]
> **Upgrading from 0.3.1:** stop writing and back up the whole database
> folder first. After maintenance of 0.3.2 or later has run, 0.3.1 can no
> longer open the database ([details](docs/RELEASE-0.3.2.md#compatibility)).
>
> The current release is **0.3.6** ([notes](docs/RELEASE-0.3.6.md)). It is
> pre-1.0: APIs and the on-disk format may still change, with version checks and compatibility tests for every format change.

---

## Why Siftwake?

Most applications that need search either ship a server next to them or glue
a key-value store to a separate search library and keep the two in sync.
**Siftwake** is one library: it stores your documents and searches them, in
your process, with one durable commit path. Writes stay atomic, readers keep
a consistent snapshot while maintenance runs in the background, and the
memory it holds stays small.

| At a glance (50,000 Turkish Wikipedia documents, warm cache) | Siftwake 0.3.3 |
| --- | --- |
| **First page, 41 queries** (sum of medians) | `19.5 ms` · Tantivy 36.4 ms · SQLite FTS5 63.8 ms |
| **Commit of 500 documents** (p50) | `45–67 ms` |
| **Peak memory while ingesting** (private commit) | `25.5–27.8 MiB` |
| **Idle after open** (private commit) | `1.3–1.4 MiB` |
| **Committing a 32 MiB document** (engine's share) | `17.7–18.9 MiB` |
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

## What's new in 0.3.5

- **Far fewer long pauses while writing.** Loading 1 million documents, the
  longest commit takes about 0.2 s instead of 1.6 s, and the load is a third
  faster.
- **Small commits are faster**: a commit of 1 to 10 documents takes about
  11 ms instead of 17–19 ms.
- **The cost:** about 15 MB more memory during such a load, and searches at
  1 million documents take about 8% longer.

Measured on Linux in the cloud; the numbers further down are from 0.3.3 on
Windows. Full list: [release notes](docs/RELEASE-0.3.5.md).

## What's new in 0.3.4

- **Safer.** Folders left by an interrupted write open again, a full disk
  refuses a commit instead of closing the database, and a damaged document no
  longer stops the rest. Checked with 288 killed processes, 270 rounds on a
  full disk and 30 forced machine resets: no acknowledged document was lost.
- **Backup and full check** while the database is in use, and **recovery** of
  a damaged one into a new folder: from Rust, the command line and the C ABI
  (version 5).
- **Fast on large, changed databases.** With 1 million documents, a word
  search after many updates and deletes takes 1.6 ms instead of 10–26 s.

Published as a pre-release because of the pauses that 0.3.5 removes. Full list: [release notes](docs/RELEASE-0.3.4.md).

## What's new in 0.3.3

- **Faster search while writing.** After a paced writer and before any
  maintenance, one reader went from 44 to 170 queries/s and the substring
  median from 12.4 to 0.8 ms; a writer beside four readers went from 1,460 to
  2,000 documents/s (50,000 documents, C ABI, warm cache, each measured right
  before and after its own change).
- **A damaged search cache no longer fails searches.** The query runs without
  it, maintenance rebuilds it, and a C ABI host gets a warning that searches
  may be slower.
- **C ABI 4.** A host can read a folder's storage format without opening it.
  Hosts that compare `sw_abi_version` for equality have to accept 4.

0.3.2 and 0.3.3 open each other's folders. Loading needs a few MiB more than
in 0.3.2. Full list: [release notes](docs/RELEASE-0.3.3.md).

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
- **Small memory footprint.** About 27 MiB peak while ingesting 50,000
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

Siftwake 0.3.3, Tantivy 0.27.0 and SQLite FTS5, measured in one session with
one harness on the same 50,000 Turkish Wikipedia documents, 500 documents per
commit, warm cache, two blocks per engine (the second in reverse order).
Every result page of every engine was checked against an independent model.

| | Siftwake 0.3.3 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | **19.5 ms** | 36.4 ms | 63.8 ms |
| 41 queries, exact count + 50 results | **23.0 ms** | 41.4 ms | 97.6 ms |
| Same, with 2–32 MiB documents in the results | **214 ms** | 816 ms | 960 ms |
| Whole-word matching, first 50 results | **15.2 ms** | 28.7 ms | 33.4 ms |
| Ingest + maintenance, four runs | 8.1–12.1 s ² | 8.5–9.1 s | 10.4–10.5 s |
| Commit of 500 documents (p50) | **45–67 ms** | 81–86 ms | 87–89 ms |
| Disk after maintenance | 134.0 MB | **127.6–128.4 MB** | 223.3 MB |
| Open to first result (p50) | 5.4–5.8 ms | 7.5–7.6 ms | **3.2–4.9 ms** |
| Single update until searchable (p50) | 17.4–18.7 ms, **1.5 ms** with the light WAL | 34.4–35.9 ms | 1.6–2.0 ms |
| Maintenance after 2–32 MiB documents | 762–793 ms | **5.0–5.5 ms** ¹ | 680–687 ms |

Memory, private commit of the benchmark process (MiB):

| | Siftwake 0.3.3 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Peak while ingesting 50,000 documents | 25.5–27.8 | 43.6–47.5 | **17.9** |
| Idle after open | 1.3–1.4 | 1.1 | **0.8** |
| After the 41-query run | **46.1–48.1** | 52.5–54.2 | 47.0–49.2 |
| Committing an 8 MiB document (engine's share) | **10.3–10.6** | 77.0–77.7 | 45.5–45.9 |
| Committing a 32 MiB document (engine's share) | **17.7–18.9** | 250.0–250.3 | 141.0–141.6 |
| Maintenance after 2–32 MiB documents: peak | 6.0–6.2 | **3.5** | **3.5** |

- Siftwake returned the fastest first page in all 41 queries, with word-start
  and with whole-word matching.
- Compare engines within one session: all three ran 1.3–1.5× faster here than
  in the 0.3.2 session on the same machine, so most of the difference to the
  0.3.2 tables is the machine.
- 0.3.3 needs a little more memory while ingesting than 0.3.2 (22.0–25.2 MiB
  then), because merges write the substring lists themselves.
- ² 12.1 s in the first run of the session, 8.1–8.5 s in the other three.
- ¹ Tantivy had no merge left to run at this step; SQLite runs `optimize`.
- Siftwake also keeps a substring index (trigrams over its dictionary words),
  so the same database answers substring queries; the Tantivy and SQLite
  indexes in this run hold words only. Substring against Tantivy's trigram
  index, 0.3.1: first page 119–180 ms against 2,753–3,621 ms
  ([report](docs/CAPI-50K-20261205.md)).
- Memory figures include the harness's own share. The engine's share of a
  commit is its peak minus the memory after the document was built.
  Cold-cache and Linux performance were not measured; searching while
  writing was measured for Siftwake only
  ([report](docs/CONCURRENT-LOAD-50K-20261217.md)).

[Full report](docs/THREE-ENGINE-50K-20261218.md) ·
[Raw logs](docs/benchmarks/three-engine-20261218/)

<details>
<summary>Per-query results — first 50 results, median in milliseconds</summary>

| Query | Siftwake | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| olduğu | **0.81** | 1.07 | 2.87 |
| büyük | **0.83** | 1.23 | 3.06 |
| ayrıca | **0.65** | 0.92 | 2.52 |
| arasında | **0.74** | 1.01 | 2.82 |
| birlikte | **0.69** | 1.25 | 2.32 |
| sanat | **0.73** | 1.16 | 2.21 |
| görenler | **0.37** | 0.60 | 0.93 |
| millî | **0.47** | 0.89 | 1.42 |
| ikinci | **0.69** | 1.18 | 2.23 |
| toplam | **0.66** | 1.30 | 1.93 |
| isimli | **0.53** | 1.18 | 1.39 |
| öldürür | **0.62** | 1.36 | 1.39 |
| ölümü | **0.57** | 1.12 | 1.67 |
| akarsu | **0.45** | 0.95 | 1.14 |
| demokratik | **0.46** | 0.90 | 1.12 |
| çalışmalarıyla | **0.54** | 1.15 | 1.34 |
| üreticisi | **0.43** | 0.75 | 1.01 |
| joseph | **0.49** | 0.88 | 1.02 |
| leyla | **0.47** | 0.79 | 1.07 |
| protest | **0.67** | 1.54 | 1.55 |
| furlong | **0.06** | 0.10 | 0.10 |
| korkaklığa | **0.09** | 0.14 | 0.19 |
| ormanların | **0.60** | 1.44 | 1.42 |
| yanıklarda | **0.09** | 0.15 | 0.15 |
| külliyatı | **0.40** | 0.79 | 0.84 |
| timmy | **0.18** | 0.30 | 0.26 |
| yüklük | **0.10** | 0.19 | 0.26 |
| ilçesine köyleri | **0.34** | 0.50 | 1.02 |
| geldiği buldu | **1.15** | 2.70 | 3.47 |
| chicago studio | **0.56** | 0.95 | 1.35 |
| kısım dişli | **0.36** | 0.68 | 1.13 |
| güzeli zafer | **0.33** | 0.45 | 0.91 |
| İnternetten hazinem | **0.04** | 0.06 | 0.06 |
| oyuncudur atlanta | **0.17** | 0.22 | 0.40 |
| kendisine çıkacağını | **0.35** | 0.61 | 1.01 |
| ve | **0.97** | 2.81 | 11.12 |
| if | **0.67** | 1.29 | 1.92 |
| id | **0.85** | 1.40 | 2.75 |
| zx | **0.25** | 0.34 | 0.37 |
| qzxkvwnever | **0.02** | 0.03 | 0.04 |
| transubstantiationz | **0.01** | 0.03 | 0.03 |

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

Known limits of 0.3.6:

- On Windows a single commit can still take 150–300 ms under steady updates
  ([details](docs/RELEASE-0.3.6.md#known-limits)). On Linux with glibc the
  allocator also keeps more memory under such a load.
- There is no relevance ranking yet; it is planned for 0.4.0.
- Maintenance after very large documents takes ~0.8 s against Tantivy's ~5 ms.
- The disk footprint is 1.05× Tantivy's word index (134.0 against 127.6 MB),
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
