<div align="center">
  <img src="assets/readme/hero-0.4.1.svg" alt="Siftwake: an embedded document database with full-text search, written in Rust. The query kitap finds kitaplarımızdan; best matches 2.4× faster than Tantivy; 13× less memory on a 32 MiB commit; about 1 MiB idle." width="100%" />

  <p>
    <a href="https://github.com/selfishloop/siftwake/releases/tag/v0.4.1"><img src="https://img.shields.io/badge/version-0.4.1-1d6ff2?style=flat-square" alt="Version 0.4.1" /></a>
    <img src="https://img.shields.io/badge/rust-1.89%2B-f97316?style=flat-square&logo=rust&logoColor=white" alt="Rust 1.89+" />
    <a href="capi/README.md"><img src="https://img.shields.io/badge/C%20ABI-Windows%20x64-0b1f44?style=flat-square" alt="C ABI for Windows x64" /></a>
    <a href="bindings/dotnet/README.md"><img src="https://img.shields.io/badge/C%23-.NET%208%2B-512bd4?style=flat-square" alt="C# library for .NET 8 and later" /></a>
    <img src="https://img.shields.io/badge/dependencies-no%20DB%20or%20search%20engine-10b981?style=flat-square" alt="No embedded database or search engine" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-6366f1?style=flat-square" alt="MIT License" /></a>
  </p>

  <p>
    <a href="#quick-start">Quick start</a> ·
    <a href="#benchmarks">Benchmarks</a> ·
    <a href="docs/API.md">Rust API</a> ·
    <a href="bindings/dotnet/README.md">C#</a> ·
    <a href="capi/README.md">C ABI</a> ·
    <a href="docs/README.md">Docs</a> ·
    <a href="docs/RELEASE-0.4.1.md">Release notes</a>
  </p>
</div>

<br />

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/benchmark-dark-0.4.1.svg">
    <img src="assets/readme/benchmark-light-0.4.1.svg" alt="Benchmark: first 50 results in key order over 41 queries — Siftwake 0.4.1 21.6 ms, Tantivy 44.5 ms, SQLite FTS5 75.4 ms; committing a 32 MiB document — Siftwake 17.9–19.1 MiB, Tantivy 250 MiB, SQLite 141–142 MiB; disk after maintenance — Siftwake 120.7–124.8 MB, Tantivy 128.4 MB, SQLite 223.3 MB" width="920" />
  </picture>
</div>

> [!IMPORTANT]
> The current release is **0.4.1** ([notes](docs/RELEASE-0.4.1.md)). It is
> pre-1.0: APIs and the on-disk format may still change between releases.
> Back up the database folder before upgrading.

---

## Why Siftwake?

Most applications that need search either ship a server next to them or glue
a key-value store to a separate search library and keep the two in sync.
**Siftwake** is one library: it stores your documents and searches them, in
your process, with one durable commit path. Writes stay atomic, readers keep
a consistent snapshot while maintenance runs in the background, and the
memory it holds stays small.

| At a glance (50,000 Turkish Wikipedia documents, warm cache) | Siftwake 0.4.1 |
| --- | --- |
| **Best matches first, 600 queries** (median, with documents) | `0.11 ms` · Tantivy 0.22–0.26 ms |
| **The same over 1 million short passages** | `0.11 ms` · Tantivy 0.16–0.23 ms |
| **First page in key order, 41 queries** (sum of medians) | `21.6 ms` · Tantivy 44.5 ms · SQLite FTS5 75.4 ms |
| **Load and maintenance** | `12.5–15.0 s` · Tantivy 21.6–25.8 s · SQLite FTS5 21.1–21.3 s |
| **Peak memory while ingesting** (private commit) | `28.9–29.9 MiB` |
| **Idle after open** (private commit) | `1.0–1.1 MiB` |
| **Committing a 32 MiB document** (engine's share) | `17.9–19.1 MiB` |
| **Disk after maintenance**, substring index included | `120.7–124.8 MB` · Tantivy 128.4 MB · SQLite FTS5 223.3 MB |

---

## What's new in 0.4.1

- **A C# library**, `Siftwake` for .NET 8 and later on Windows x64: open,
  write, search, read back. A search costs at most 0.01 ms more than through
  the C ABI. [Guide](bindings/dotnet/README.md)
- **Smaller files**: 804 MB instead of 1,066 MB for 1 million generated
  documents of 1,000 bytes, 306 MB instead of 416 MB for 1 million passages of
  about 300 bytes.
- **Faster searches for very common words**: the first 100 results of a word in
  half of 1 million documents take 0.1 ms, before 0.55 ms; its exact count
  0.5 ms, before 3.6 ms.
- **Faster filters on numbers**, now also in the C ABI and in C#.
- **Document files end in `.swdb`.** Databases of 0.4.0 open as they are, but
  0.4.0 cannot open them afterwards: back up the folder first.

[Release notes](docs/RELEASE-0.4.1.md). Earlier: [0.4.0](docs/RELEASE-0.4.0.md) best matches first, commits of
any size, large files merge by themselves · [0.3.6](docs/RELEASE-0.3.6.md)
steadier writes, less memory while open · [0.3.5](docs/RELEASE-0.3.5.md) shorter
pauses and faster small commits · [0.3.4](docs/RELEASE-0.3.4.md) backup, full
check and recovery.

---

## Key features

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/features-dark-0.4.1.svg">
  <img src="assets/readme/features-light-0.4.1.svg" alt="Search as you type, Turkish-aware folding, fast first pages, atomic crash-safe commits, snapshot readers, small memory" width="100%" />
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
- **Best matches first**: BM25 ranking over title and text, also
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
- **C# library** for .NET 8 and later on Windows x64:
  [`Siftwake`](bindings/dotnet/README.md).
- **C ABI for Windows x64** with host-driven maintenance ticks:
  [`capi`](capi/README.md).
- **JSON Lines command line** for other processes and quick experiments.

</details>

The storage engine, WAL, recovery and indexes are implemented in this
repository. No other database or search engine is embedded.

---

## Quick start

Add the dependency (Rust 1.89 or newer):

```toml
[dependencies]
siftwake = { git = "https://github.com/selfishloop/siftwake", tag = "v0.4.1" }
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

### C#

Download `Siftwake.0.4.1.nupkg` from the
[release](https://github.com/selfishloop/siftwake/releases/tag/v0.4.1) into a
folder of its own and add the folder as a package source:

```
dotnet nuget add source C:\packages\siftwake --name siftwake
dotnet add package Siftwake
```

```csharp
using Siftwake;

using var index = SiftwakeIndex.Open("search-index");
index.Upsert(1, "Ankara'nın kitaplarımızdan seçtiği raporlar", title: "Notlar");
foreach (var id in index.Search("kitap ankara").Ids)
    Console.WriteLine($"{id}: {index.Get(id)?.Title}"); // 1: Notlar
```

.NET 8 or later on Windows x64; the native library is in the package.
[Guide](bindings/dotnet/README.md)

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

A C ABI for Windows x64 lives in [`capi`](capi/README.md).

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
reverse links, return whole documents or keys only, and sort by relevance,
by key or by a declared integer field.

## Benchmarks

Siftwake 0.4.1 with its default settings, measured on 29 December 2026.
Compare engines within one table only: the tables come from different machines.
All results are with a warm cache.

### Best matches first

600 random queries of one to three terms, first 10 results by BM25 **with
their documents**, median, one reader, Linux, 4 CPU cores.

| | Siftwake | Siftwake, one file ᵃ | Tantivy 0.27.0 | Tantivy, one segment ᵃ |
| --- | ---: | ---: | ---: | ---: |
| 50,000 Wikipedia documents: whole words | **0.11 ms** | **0.09 ms** | 0.26 ms | 0.22 ms |
| Words that start with the term ᵇ | **0.15 ms** | **0.12 ms** | 1.37 ms | 0.73 ms |
| 1 million short passages of them: whole words | **0.11 ms** | **0.06 ms** | 0.23 ms | 0.16 ms |
| Words that start with the term ᵇ | **0.21 ms** | **0.14 ms** | 2.37 ms | 1.16 ms |
| *Keys only* ᶜ, 50,000 documents: whole words | **0.03 ms** | **0.02 ms** | 0.08 ms | 0.03 ms |
| *Keys only* ᶜ, 1 million passages: whole words | **0.08 ms** | **0.04 ms** | 0.15 ms | 0.05 ms |

- ᵃ After `merge_all` in Siftwake and a merge of all segments in Tantivy; the
  other columns are as each engine leaves its files by itself.
- ᵇ The default in Siftwake. Tantivy has no ready query for whole words and word
  starts together; ours is built from its prefix query, and a faster one may exist.
- ᶜ Easier work: Tantivy returns only its internal document number.
- With documents and whole words, Siftwake was faster than Tantivy in 593 of 600
  queries on the documents.
- Bold: the faster of the two in the same state.
- The passages are the same texts cut after 300 bytes.

[Raw data](docs/benchmarks/final-20261229/results.txt)

### 50,000 Wikipedia documents, results in key order

Easier work than ranking: a first page in key order is done as soon as it is
full. Siftwake, Tantivy 0.27.0 and SQLite FTS5 in one session with one harness
on the same 50,000 Turkish Wikipedia documents, 500 per commit, two blocks per
engine (the second in reverse order), on a cloud machine with Windows Server
2022 and 4 logical processors. Every result page of every engine was checked
against an independent model.

| | Siftwake 0.4.1 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | **21.6 ms** | 44.5 ms | 75.4 ms |
| 41 queries, exact count + 50 results | **21.1 ms** | 48.8 ms | 114.6 ms |
| Same as the first row, with 2–32 MiB documents in the results | **453 ms** | 1,496 ms | 1,362 ms |
| Whole-word matching, first 50 results | **17.6 ms** | 36.9 ms | 40.8 ms |
| Load + maintenance | **12.5–15.0 s** | 21.6–25.8 s | 21.1–21.3 s |
| Commit of 500 documents (p50) | **114–140 ms** | 209–247 ms | 185–190 ms |
| Disk after maintenance | **120.7–124.8 MB** | 128.4 MB | 223.3 MB |
| Open to first result (p50) | 5.5–6.6 ms | 5.8–6.0 ms | **3.8–6.1 ms** |
| Single update until searchable (p50) | **5.9–6.1 ms** | 117–123 ms | **5.8–6.2 ms** |
| Maintenance after 2–32 MiB documents | 580–648 ms | **4–5 ms** ¹ | 1,180–1,261 ms |

Memory, private commit of the benchmark process (MiB):

| | Siftwake 0.4.1 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Peak while loading 50,000 documents | 28.9–29.9 | 41.9–43.0 | **17.7–17.8** |
| Idle after open | 1.0–1.1 | 0.9–1.0 | **0.7** |
| After the 41-query run | **45.4–48.2** | 52.2–53.5 | 46.9–49.1 |
| Committing an 8 MiB document (engine's share) | **13.4–14.3** | 77–78 | 45–46 |
| Committing a 32 MiB document (engine's share) | **17.9–19.1** | 250 | 141–142 |

- Siftwake returned the first page fastest in all 41 queries, with word-start
  matching and with whole words.
- ¹ Tantivy had no merge left to run at this step; SQLite runs `optimize`.
- Siftwake also keeps a substring index (trigrams over its dictionary words),
  so the same database answers substring queries; the Tantivy and SQLite
  indexes in this run hold words only.
- Memory figures include the harness's own share. The engine's share of a
  commit is its peak minus the memory after the document was built.

[Full report](docs/THREE-ENGINE-50K-20261229.md) ·
[Raw data](docs/benchmarks/three-engine-20261229)

### 1 million generated documents, keys only

Easier work again: searches return keys, not documents, and are not ranked.
Linux, 4 CPU cores, documents of about 1,000 bytes, 1,000 per commit, one run
per engine, one after another on one machine. Medians for the first 50 results
unless a row says otherwise.

| | Siftwake 0.4.1 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Load | **77 s** | 99 s | 193 s |
| Maintenance after the load | **12 s** | 34 s | **12 s** |
| Longest commit | **0.20 s** | 0.54 s | 0.86 s |
| Peak resident memory during the load ² | 280 MB | 291 MB | **50 MB** |
| Peak resident memory with the maintenance ² | 340 MB | 1,185 MB | **51 MB** |
| Disk after maintenance | **804 MB** | 1,035 MB | 1,979 MB |
| First 100 results, a word in half of the documents | 0.11 ms | 11.6 ms | **0.02 ms** |
| Newest first, a word in 1,000 documents | **0.3 ms** | 6.0 ms | 0.8 ms |
| Newest first, a word in half of the documents | **1.3 ms** | 13.9 ms | 925 ms |
| Exact count, a word in 1,000 documents | **0.07 ms** | 5.8 ms | **0.07 ms** |
| Exact count, a word in half of the documents | **0.5 ms** | 8.4 ms | 23.3 ms |
| Start of a word, in half of the documents | **0.6 ms** | 12.1 ms | 17.9 ms |

² Includes mapped files, which the system can take back. Raw data:
[scale.jsonl](docs/benchmarks/suite/20261229-0910-934201fb-worktree-vm1/light/scale.jsonl).

<details>
<summary>Per-query results, 50,000 documents — first 50 results in key order, median in milliseconds</summary>

| Query | Siftwake | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| olduğu | **0.66** | 1.34 | 3.34 |
| büyük | **0.78** | 1.64 | 3.60 |
| ayrıca | **0.65** | 1.24 | 2.98 |
| arasında | **0.66** | 1.26 | 3.29 |
| birlikte | **0.72** | 1.55 | 2.75 |
| sanat | **0.73** | 1.56 | 2.66 |
| görenler | **0.47** | 0.73 | 1.14 |
| millî | **0.53** | 0.97 | 1.65 |
| ikinci | **0.71** | 1.46 | 2.66 |
| toplam | **0.72** | 1.55 | 2.34 |
| isimli | **0.61** | 1.34 | 1.75 |
| öldürür | **0.70** | 1.60 | 1.89 |
| ölümü | **0.61** | 1.37 | 1.90 |
| akarsu | **0.55** | 1.12 | 1.25 |
| demokratik | **0.53** | 0.98 | 1.21 |
| çalışmalarıyla | **0.61** | 1.33 | 1.49 |
| üreticisi | **0.53** | 0.99 | 1.04 |
| joseph | **0.59** | 1.11 | 1.30 |
| leyla | **0.56** | 0.87 | 0.99 |
| protest | **0.77** | 1.72 | 2.14 |
| furlong | **0.07** | 0.08 | 0.10 |
| korkaklığa | **0.08** | 0.20 | 0.22 |
| ormanların | **0.67** | 1.41 | 1.73 |
| yanıklarda | **0.09** | 0.20 | 0.22 |
| külliyatı | **0.45** | 1.05 | 1.22 |
| timmy | **0.24** | 0.34 | 0.36 |
| yüklük | **0.13** | 0.22 | 0.26 |
| ilçesine köyleri | **0.42** | 0.59 | 1.03 |
| geldiği buldu | **1.25** | 3.07 | 4.24 |
| chicago studio | **0.62** | 1.20 | 1.58 |
| kısım dişli | **0.40** | 0.87 | 1.27 |
| güzeli zafer | **0.36** | 0.58 | 0.95 |
| İnternetten hazinem | **0.04** | 0.05 | 0.06 |
| oyuncudur atlanta | **0.17** | 0.29 | 0.40 |
| kendisine çıkacağını | **0.36** | 0.83 | 1.24 |
| ve | **1.62** | 3.78 | 13.00 |
| if | **0.75** | 1.67 | 2.29 |
| id | **0.84** | 1.88 | 3.35 |
| zx | **0.28** | 0.41 | 0.45 |
| qzxkvwnever | **0.02** | 0.03 | 0.04 |
| transubstantiationz | **0.01** | 0.03 | 0.03 |

</details>

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/architecture-dark-0.4.1.svg">
  <img src="assets/readme/architecture-light-0.4.1.svg" alt="Write path: your app commits one synced WAL frame, which becomes an immutable run (compressed documents, word dictionary, field postings); background maintenance merges runs, builds the gram index and order caches and reclaims old revisions. Read path: search and snapshot readers read a consistent snapshot of the published runs, verified on open and as they are read." width="100%" />
</picture>

Each commit is written to a checksummed write-ahead log and then to an
immutable run: the documents (compressed one by one: short ones with zstd, the others with LZ4) plus their indexes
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

Good to know about 0.4.1 ([more](docs/RELEASE-0.4.1.md#good-to-know)):

- One process owns a database directory; other processes use the JSON Lines
  interface of that process.
- The C# library and the C ABI are for Windows x64. The Rust library runs on
  Windows and Linux.
- On Linux, allow at least 128 open files when loading large databases.
- On Linux, `MALLOC_ARENA_MAX=2` or jemalloc in your program keeps the memory of
  a process that writes all day lowest.
- Run maintenance regularly when you use substring search: it keeps it fast.

## Documentation

- [Getting started](docs/GETTING-STARTED.md): build, test and first use
- [Rust API](docs/API.md) and [CLI](docs/CLI.md)
- [Engine contracts](docs/ENGINE.md) and [limits](docs/ENGINE.md#limits)
- [Performance](docs/PERFORMANCE.md) and [release notes](docs/RELEASE-0.4.1.md)
- [Documentation index](docs/README.md) · [Brand guide](docs/BRAND.md)

Contributors: run `cargo fmt --check`, `cargo clippy --all-targets -- -D
warnings` and `cargo test --lib --tests`, and read [AGENTS.md](AGENTS.md)
before running corpus or performance tooling.

## License

MIT, see [LICENSE](LICENSE). The logo typography and its font license are
described in the [brand assets](assets/brand/README.md).
