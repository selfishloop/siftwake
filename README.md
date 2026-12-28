<div align="center">
  <img src="assets/readme/hero-0.4.0.svg" alt="Siftwake: an embedded document database with full-text search, written in Rust. The query kitap finds kitaplarımızdan; best matches 2.5× faster than Tantivy; 14× less memory on a 32 MiB commit; about 1 MiB idle." width="100%" />

  <p>
    <a href="https://github.com/selfishloop/siftwake/releases/tag/v0.4.0"><img src="https://img.shields.io/badge/version-0.4.0-1d6ff2?style=flat-square" alt="Version 0.4.0" /></a>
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
    <a href="docs/RELEASE-0.4.0.md">Release notes</a>
  </p>
</div>

<br />

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/benchmark-dark-0.4.0.svg">
    <img src="assets/readme/benchmark-light-0.4.0.svg" alt="Benchmark: first 50 results in key order over 41 queries — Siftwake 0.4.0 20.6 ms, Tantivy 45.3 ms, SQLite FTS5 72.7 ms; committing a 32 MiB document — Siftwake 17.9–18.5 MiB, Tantivy 250 MiB, SQLite 141–142 MiB; disk after maintenance — Siftwake 130.1–132.5 MB, Tantivy 128.4 MB, SQLite 223.3 MB" width="920" />
  </picture>
</div>

> [!IMPORTANT]
> The current release is **0.4.0** ([notes](docs/RELEASE-0.4.0.md)). It is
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

| At a glance (50,000 Turkish Wikipedia documents, warm cache) | Siftwake 0.4.0 |
| --- | --- |
| **Best matches first, 600 queries** (median, with documents) | `0.09 ms` · Tantivy 0.23–0.26 ms |
| **The same over 1 million short passages** | `0.10 ms` · Tantivy 0.16–0.26 ms |
| **First page in key order, 41 queries** (sum of medians) | `20.6 ms` · Tantivy 45.3 ms · SQLite FTS5 72.7 ms |
| **Load and maintenance** | `11.8–12.5 s` · Tantivy 19.9–20.4 s · SQLite FTS5 20.2–20.5 s |
| **Peak memory while ingesting** (private commit) | `27.5–31.2 MiB` |
| **Idle after open** (private commit) | `1.1–1.3 MiB` |
| **Committing a 32 MiB document** (engine's share) | `17.9–18.5 MiB` |
| **Disk after maintenance**, substring index included | `130.1–132.5 MB` |

---

## What's new in 0.4.0

- **Best matches first.** `Sort::Relevance` ranks by BM25: rare terms,
  frequent use, short documents and titles count more.
- **Small commits are light by default**: one synced append to the log,
  searchable at once and as durable as before.
- **Commits of any size.** 1 million generated documents in one commit took
  48 s with a peak of 92 MB; it is there whole or not at all.
- **Smaller files**: 1,066 MB instead of about 1,415 MB for 1 million generated
  documents.
- **Faster loads**: on the same Windows machine 50,000 documents load in
  11.8–12.5 s, 15.2–15.5 s with 0.3.6.
- **Large files merge by themselves.** Maintenance keeps a large database in
  fewer files, which makes searches faster; `merge_all` makes it one file on
  request.
- **Few open files**: on Linux 1 million documents open and search with a limit
  of 64 open files.

[Release notes](docs/RELEASE-0.4.0.md), with what it costs and the known
limits. Earlier: [0.3.6](docs/RELEASE-0.3.6.md) steadier writes, less memory
while open · [0.3.5](docs/RELEASE-0.3.5.md) shorter pauses and faster small
commits · [0.3.4](docs/RELEASE-0.3.4.md) backup, full check and recovery ·
[0.3.3](docs/RELEASE-0.3.3.md) faster search while writing.

---

## Key features

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/features-dark-0.4.0.svg">
  <img src="assets/readme/features-light-0.4.0.svg" alt="Search as you type, Turkish-aware folding, fast first pages, atomic crash-safe commits, snapshot readers, small memory" width="100%" />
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
siftwake = { git = "https://github.com/selfishloop/siftwake", tag = "v0.4.0" }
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
reverse links, return whole documents or keys only, and sort by relevance,
by key or by a declared integer field.

## Benchmarks

Siftwake 0.4.0 with its default settings, measured on 27 and 28 December 2026.
Compare engines within one table only: the tables come from different machines.
All results are with a warm cache.

### Best matches first

600 random queries of one to three terms, first 10 results by BM25 **with
their documents**, median, one reader, Linux, 4 CPU cores.

| | Siftwake | Siftwake, one file ᵃ | Tantivy 0.27.0 | Tantivy, one segment ᵃ |
| --- | ---: | ---: | ---: | ---: |
| 50,000 Wikipedia documents: whole words | **0.09 ms** | **0.08 ms** | 0.26 ms | 0.23 ms |
| Words that start with the term ᵇ | **0.13 ms** | **0.11 ms** | 1.37 ms | 0.73 ms |
| 1 million short passages of them: whole words | **0.10 ms** | **0.06 ms** | 0.26 ms | 0.16 ms |
| Words that start with the term ᵇ | **0.19 ms** | **0.12 ms** | 2.70 ms | 1.14 ms |
| *Keys only* ᶜ, 50,000 documents: whole words | **0.03 ms** | **0.02 ms** | 0.08 ms | 0.03 ms |
| *Keys only* ᶜ, 1 million passages: whole words | **0.08 ms** | **0.04 ms** | 0.19 ms | 0.05 ms |

- ᵃ After `merge_all` in Siftwake and a merge of all segments in Tantivy; the
  other columns are as each engine leaves its files by itself.
- ᵇ The default in Siftwake. Tantivy has no ready query for whole words and word
  starts together; ours is built from its prefix query, and a faster one may exist.
- ᶜ Easier work: Tantivy returns only its internal document number.
- With documents and whole words, Siftwake was faster than Tantivy in 597 of 600
  queries on the documents and 599 of 600 on the passages.
- Tantivy is faster for a single rare word with keys only when both are in one
  file (0.007 against 0.010 ms). Its whole-word search was also faster than our
  default word-start search in 70 of 600 queries on the documents and 164 of 600
  on the passages, mostly with two or three terms.
- Bold: the faster of the two in the same state.
- The passages are the same texts cut after 300 bytes. 1 million long documents
  were not measured, and neither was a cold cache.

[Raw data](docs/benchmarks/final-20261228/results.txt)

### 50,000 Wikipedia documents, results in key order

Easier work than ranking: a first page in key order is done as soon as it is
full. Siftwake, Tantivy 0.27.0 and SQLite FTS5 in one session with one harness
on the same 50,000 Turkish Wikipedia documents, 500 per commit, two blocks per
engine (the second in reverse order), on a cloud machine with Windows Server
2022 and 4 logical processors. Every result page of every engine was checked
against an independent model.

| | Siftwake 0.4.0 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | **20.6 ms** | 45.3 ms | 72.7 ms |
| 41 queries, exact count + 50 results | **21.1 ms** | 49.2 ms | 107.7 ms |
| Same as the first row, with 2–32 MiB documents in the results | **455 ms** | 1,492 ms | 1,438 ms |
| Whole-word matching, first 50 results | **16.9 ms** | 36.9 ms | 42.2 ms |
| Load + maintenance | **11.8–12.5 s** | 19.9–20.4 s | 20.2–20.5 s |
| Commit of 500 documents (p50) | **106–109 ms** | 189–199 ms | 180–183 ms |
| Disk after maintenance | 130.1–132.5 MB | **128.4 MB** | 223.3 MB |
| Open to first result (p50) | 5.6–6.2 ms | 5.8 ms | **4.0–5.5 ms** |
| Single update until searchable (p50) | 5.6–5.7 ms ¹ | 101–102 ms | **5.3–5.5 ms** |
| Maintenance after 2–32 MiB documents | 515–538 ms | **4–5 ms** ² | 1,115–1,144 ms |

Memory, private commit of the benchmark process (MiB):

| | Siftwake 0.4.0 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Peak while loading 50,000 documents | 27.5–31.2 | 41.6–44.1 | **17.7–17.8** |
| Idle after open | 1.1–1.3 | 1.0 | **0.7** |
| After the 41-query run | **45.5–48.1** | 51.6–53.8 | 46.8–49.3 |
| Committing an 8 MiB document (engine's share) | **13.9–14.6** | 77–78 | 45–46 |
| Committing a 32 MiB document (engine's share) | **17.9–18.5** | 250 | 141–142 |

- Siftwake returned the first page fastest in all 41 queries with word-start
  matching, and in 40 with whole words (the other is a tie with Tantivy).
- ¹ 48–55 ms with direct commits (`streamed_wal_layer: false`).
- ² Tantivy had no merge left to run at this step; SQLite runs `optimize`.
- Siftwake also keeps a substring index (trigrams over its dictionary words),
  so the same database answers substring queries; the Tantivy and SQLite
  indexes in this run hold words only.
- Memory figures include the harness's own share. The engine's share of a
  commit is its peak minus the memory after the document was built.
  Cold-cache performance was not measured.

[Full report](docs/THREE-ENGINE-50K-20261227.md) ·
[Raw data](docs/benchmarks/three-engine-20261227)

### 1 million generated documents, keys only

Easier work again: searches return keys, not documents, and are not ranked.
Linux, 4 CPU cores, documents of about 1,000 bytes, 1,000 per commit, one run
per engine, one after another on one machine. Medians for the first 50 results
unless a row says otherwise.

| | Siftwake 0.4.0 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Load | **76 s** | 101 s | 223 s |
| Maintenance after the load | 15 s | 34 s | **12 s** |
| Longest commit | **0.18 s** | 0.45 s | 0.86 s |
| Peak resident memory during the load ³ | 210 MB | 280 MB | **50 MB** |
| Peak resident memory with the maintenance ³ | 352 MB | 1,178 MB | **51 MB** |
| Disk after maintenance | 1,066 MB | **1,035 MB** | 1,979 MB |
| First 100 results, a word in half of the documents | 0.5 ms | 11.6 ms | **0.02 ms** |
| Newest first, a word in 1,000 documents | **0.2 ms** | 5.8 ms | 0.8 ms |
| Newest first, a word in half of the documents | **1.3 ms** | 13.8 ms | 894 ms |
| Exact count, a word in 1,000 documents | **0.07 ms** | 5.7 ms | **0.07 ms** |
| Exact count, a word in half of the documents | **4.0 ms** | 8.4 ms | 24.2 ms |
| Start of a word, in half of the documents | **0.7 ms** | 12.0 ms | 18.1 ms |

SQLite is also faster for the first results of any word, and Tantivy when only
one result is asked for and the word is common. ³ Includes mapped files, which
the system can take back. Raw data:
[scale.jsonl](docs/benchmarks/suite/20261227-1107-046b9d68-worktree/default/scale.jsonl).

<details>
<summary>Per-query results, 50,000 documents — first 50 results in key order, median in milliseconds</summary>

| Query | Siftwake | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| olduğu | **0.65** | 1.34 | 3.05 |
| büyük | **0.75** | 1.65 | 3.35 |
| ayrıca | **0.62** | 1.23 | 2.66 |
| arasında | **0.63** | 1.29 | 2.91 |
| birlikte | **0.69** | 1.46 | 2.61 |
| sanat | **0.71** | 1.60 | 2.62 |
| görenler | **0.40** | 0.75 | 1.10 |
| millî | **0.49** | 0.98 | 1.50 |
| ikinci | **0.68** | 1.55 | 2.57 |
| toplam | **0.69** | 1.56 | 2.27 |
| isimli | **0.58** | 1.28 | 1.75 |
| öldürür | **0.68** | 1.57 | 1.97 |
| ölümü | **0.60** | 1.55 | 1.96 |
| akarsu | **0.51** | 1.07 | 1.29 |
| demokratik | **0.51** | 1.12 | 1.21 |
| çalışmalarıyla | **0.58** | 1.36 | 1.62 |
| üreticisi | **0.47** | 0.96 | 1.14 |
| joseph | **0.55** | 1.07 | 1.36 |
| leyla | **0.51** | 0.94 | 1.10 |
| protest | **0.75** | 1.71 | 2.15 |
| furlong | **0.07** | 0.10 | 0.10 |
| korkaklığa | **0.09** | 0.21 | 0.23 |
| ormanların | **0.64** | 1.45 | 1.73 |
| yanıklarda | **0.10** | 0.18 | 0.20 |
| külliyatı | **0.45** | 1.03 | 1.30 |
| timmy | **0.21** | 0.35 | 0.35 |
| yüklük | **0.12** | 0.22 | 0.26 |
| ilçesine köyleri | **0.37** | 0.60 | 0.92 |
| geldiği buldu | **1.26** | 3.16 | 4.22 |
| chicago studio | **0.62** | 1.29 | 1.54 |
| kısım dişli | **0.40** | 0.85 | 1.22 |
| güzeli zafer | **0.35** | 0.61 | 0.87 |
| İnternetten hazinem | **0.04** | 0.05 | 0.07 |
| oyuncudur atlanta | **0.16** | 0.31 | 0.39 |
| kendisine çıkacağını | **0.38** | 0.85 | 1.23 |
| ve | **1.54** | 3.80 | 11.88 |
| if | **0.72** | 1.80 | 2.31 |
| id | **0.80** | 1.93 | 3.21 |
| zx | **0.23** | 0.41 | 0.45 |
| qzxkvwnever | **0.02** | 0.03 | 0.04 |
| transubstantiationz | **0.02** | 0.03 | 0.03 |

</details>

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/architecture-dark-0.4.0.svg">
  <img src="assets/readme/architecture-light-0.4.0.svg" alt="Write path: your app commits one synced WAL frame, which becomes an immutable run (LZ4 documents, word dictionary, field postings); background maintenance merges runs, builds the gram index and order caches and reclaims old revisions. Read path: search and snapshot readers read a consistent snapshot of the published runs, verified on open and as they are read." width="100%" />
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

Known limits of 0.4.0 ([more](docs/RELEASE-0.4.0.md#known-limits)):

- **Memory while writing a large database:** 103–147 MB of private memory to
  load 1 million short documents on Windows, 180–190 MB after two hours of
  steady writes on Linux.
- With direct commits (not the default) a commit in a growing database took up
  to 1.6 s; the cause is not known. With the default the longest was 110 ms in
  the same two-hour test and 277 ms in eight hours.
- On Windows a single commit can still take 150–350 ms under steady updates.
  Loading 1 million documents it was 0.4–0.7 s at most, beside searches that fill
  every core up to 1.7 s.
- A range filter can take 0.3–0.4 ms longer in some databases.
- Loading needs a limit of more than 64 open files on Linux; 128 are enough
  for 300,000 documents. 10 million documents were not tried.
- Relevance with substring matching is slow for three or more very common
  pieces: 10–55 ms on 50,000 documents.
- Maintenance after very large documents takes ~0.5 s on Windows against
  Tantivy's ~4 ms.
- The disk footprint is 1.01–1.03× Tantivy's word index, with the substring
  index included.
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
- [Performance](docs/PERFORMANCE.md) and [release notes](docs/RELEASE-0.4.0.md)
- [Documentation index](docs/README.md) · [Brand guide](docs/BRAND.md)

Contributors: run `cargo fmt --check`, `cargo clippy --all-targets -- -D
warnings` and `cargo test --lib --tests`, and read [AGENTS.md](AGENTS.md)
before running corpus or performance tooling.

## License

MIT, see [LICENSE](LICENSE). The logo typography and its font license are
described in the [brand assets](assets/brand/README.md).
