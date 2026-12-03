<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/siftwake-logo-dark.svg">
  <img src="assets/brand/siftwake-logo.svg" alt="Siftwake" width="540">
</picture>

# Siftwake

**Document storage. Content search.**

Siftwake is an embedded document database with full-text search, written in
Rust. It runs inside your application: no server, no external engine. You
store documents with text and metadata, and search them by word, word start
or substring while the database keeps taking writes.

**0.3.0** · MIT license · APIs may still change before 1.0 ·
[Release notes](docs/RELEASE-0.3.0.md)

## Highlights

- **Search as you type.** Word-start matching by default: `kitap` finds
  *kitaplarımızdan*, `ankara` finds *Ankara'nın*. Whole-word and substring
  matching are one option away. Unicode lowercase and Turkish folding
  (`İ/ı → i`, `ş → s`, `ğ → g`, …) are built in.
- **Fast first pages.** A first page returns as soon as it is full, with a
  proved lower bound on the total ("50+"). Exact counts, key order or an
  integer field such as `mtime`, and cancellation are part of the query.
- **Small memory footprint.** About 20 MiB peak while ingesting 50,000
  documents, about 2 MiB idle. Documents up to 32 MiB each.
- **Atomic, durable writes.** Each commit is one synced WAL frame with up to
  10,000 puts and deletes, with optional "missing" or version guards.
- **Consistent readers.** Snapshots keep a committed view while new commits
  and background maintenance continue.
- **Crash-safe by construction.** Checksummed source records, WAL replay and
  immutable runs. Indexes are derived from those sources, and an intact
  index never vouches for a damaged source.

The storage engine, WAL, recovery and indexes are implemented in this
repository. No other database or search engine is embedded.

## Quick start

Add the dependency (Rust 1.89 or newer):

```toml
[dependencies]
siftwake = { git = "https://github.com/selfishloop/siftwake", tag = "v0.3.0" }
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

Siftwake 0.3.0, Tantivy 0.27.0 and SQLite FTS5, measured in one session with
one harness on the same 50,000 Turkish Wikipedia documents, 500 documents per
commit, warm cache. Every result page of every engine was checked against an
independent model.

| | Siftwake 0.3.0 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | **19.6 ms** | 33.4 ms | 65.8 ms |
| 41 queries, exact count + 50 results | **23.1 ms** | 37.8 ms | 100.0 ms |
| Same, with 2–32 MiB documents in the results | **257 ms** | 967 ms | 1,182 ms |
| Ingest + maintenance | **10.3–11.8 s** | 11.9–13.0 s | 14.0–14.4 s |
| Disk after maintenance | 169.6 MB | **127.6–128.4 MB** | 223.3 MB |
| Peak memory while ingesting | 23.2–24.1 MiB | 44.9–46.8 MiB | **17.8 MiB** |
| Idle memory | 1.2 MiB | 1.0–1.1 MiB | **0.8 MiB** |
| Open to first result (p50) | **5.4 ms** | 6.4 ms | 5.5 ms |
| Single update until searchable (p50) | 26.6 ms, 2.4 ms with the light WAL | 44.7 ms | **2.3 ms** |
| Maintenance after 2–32 MiB documents | 983–1,015 ms | **4.4–4.7 ms** | 745–777 ms |

- Siftwake returned the fastest first page in 40 of the 41 queries; the one
  it trails, by 0.02 ms. Word matching: 16.6 ms against 30.0 and 35.2 ms.
- Siftwake also keeps a substring index (trigrams over its dictionary words),
  so the same database answers substring queries; the Tantivy and SQLite
  indexes in this run hold words only.
- Memory is the operating system's private commit for the whole benchmark
  process. Cold-cache, concurrent-load and Linux performance were not
  measured.

[Full report and configurations](docs/THREE-ENGINE-50K-20261203.md) ·
[Raw logs](docs/benchmarks/three-engine-20261203/)

<details>
<summary>Per-query results — first 50 results, median in milliseconds</summary>

| Query | Siftwake | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| olduğu | **0.85** | 1.00 | 2.90 |
| büyük | **0.83** | 1.20 | 3.13 |
| ayrıca | **0.68** | 0.90 | 2.56 |
| arasında | **0.77** | 1.03 | 2.91 |
| birlikte | **0.71** | 1.11 | 2.41 |
| sanat | **0.74** | 1.15 | 2.28 |
| görenler | **0.39** | 0.57 | 1.07 |
| millî | **0.47** | 0.67 | 1.48 |
| ikinci | **0.69** | 1.10 | 2.33 |
| toplam | **0.65** | 1.12 | 2.03 |
| isimli | **0.53** | 1.21 | 1.55 |
| öldürür | **0.62** | 1.09 | 1.69 |
| ölümü | **0.58** | 1.04 | 1.70 |
| akarsu | **0.45** | 0.75 | 1.01 |
| demokratik | **0.46** | 0.73 | 1.00 |
| çalışmalarıyla | **0.55** | 0.98 | 1.22 |
| üreticisi | **0.44** | 0.81 | 0.94 |
| joseph | **0.49** | 0.92 | 1.16 |
| leyla | **0.45** | 0.79 | 0.94 |
| protest | **0.67** | 1.26 | 1.86 |
| furlong | **0.06** | 0.07 | 0.09 |
| korkaklığa | **0.09** | 0.17 | 0.19 |
| ormanların | **0.60** | 0.98 | 1.38 |
| yanıklarda | **0.08** | 0.15 | 0.19 |
| külliyatı | **0.41** | 0.72 | 0.95 |
| timmy | **0.21** | 0.34 | 0.50 |
| yüklük | **0.11** | 0.16 | 0.20 |
| ilçesine köyleri | **0.36** | 0.47 | 1.05 |
| geldiği buldu | **1.16** | 2.36 | 3.56 |
| chicago studio | **0.53** | 0.86 | 1.31 |
| kısım dişli | **0.37** | 0.62 | 1.15 |
| güzeli zafer | **0.32** | 0.52 | 0.85 |
| İnternetten hazinem | 0.06 | **0.04** | 0.07 |
| oyuncudur atlanta | **0.17** | 0.19 | 0.47 |
| kendisine çıkacağını | **0.36** | 0.67 | 1.17 |
| ve | **0.95** | 2.80 | 11.34 |
| if | **0.67** | 1.14 | 1.95 |
| id | **0.83** | 1.34 | 2.82 |
| zx | **0.24** | 0.33 | 0.35 |
| qzxkvwnever | **0.02** | **0.02** | 0.04 |
| transubstantiationz | **0.01** | 0.02 | 0.03 |

</details>

## How it works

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

0.3.0 is a pre-1.0 release; APIs and the on-disk format may still change,
with version checks and compatibility tests for every format change. Known
limits:

- Maintenance after very large documents takes ~1 s against Tantivy's ~5 ms.
- The disk footprint is 1.33× Tantivy's.
- Mapped reads (fewer system calls) are used on Windows only.
- The light WAL layer for very fast single updates is opt-in.
- One process owns a database directory; other processes use the JSON Lines
  interface of that process.

## Documentation

- [Getting started](docs/GETTING-STARTED.md): build, test and first use
- [Rust API](docs/API.md) and [CLI](docs/CLI.md)
- [Engine contracts](docs/ENGINE.md) and [limits](docs/ENGINE.md#limits)
- [Performance](docs/PERFORMANCE.md) and [release notes](docs/RELEASE-0.3.0.md)
- [Documentation index](docs/README.md) · [Brand guide](docs/BRAND.md)

Contributors: run `cargo fmt --check`, `cargo clippy --all-targets -- -D
warnings` and `cargo test --lib --tests`, and read [AGENTS.md](AGENTS.md)
before running corpus or performance tooling.

## License

MIT, see [LICENSE](LICENSE). The logo typography and its font license are
described in the [brand assets](assets/brand/README.md).
