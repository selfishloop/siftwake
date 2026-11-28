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

**0.2.0** · MIT license · APIs may still change before 1.0 ·
[Release notes](docs/RELEASE-0.2.0.md)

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
siftwake = { git = "https://github.com/selfishloop/siftwake", tag = "v0.2.0" }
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

Siftwake 0.2.0, Tantivy 0.27.0 and SQLite FTS5, measured in one session with
one harness on the same 50,000 Turkish Wikipedia documents, 500 documents per
commit, warm cache. Every result page of every engine was checked against an
independent model.

| | Siftwake 0.2.0 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results (sum of medians) | **22.8 ms** | 32.9 ms | 63.8 ms |
| 41 queries, exact count + 50 results | **26.0 ms** | 36.9 ms | 97.9 ms |
| Same, with 2–32 MiB documents in the results | **271 ms** | 782 ms | 944 ms |
| Ingest + maintenance | 20.4–21.5 s | **10.0–10.2 s** | 10.7–10.8 s |
| Disk after maintenance | 270.5 MB | **128.4 MB** | 223.3 MB |
| Peak memory while ingesting | 18.0–20.6 MiB | 42.4–43.2 MiB | **17.8 MiB** |
| Idle memory | 2.3 MiB | 1.0–1.1 MiB | **0.8 MiB** |
| Open to first result (p50) | 26.0 ms | 6.1 ms | **5.2 ms** |
| Single update until searchable (p50) | 34.1 ms, **1.6 ms** with the light WAL | 42.9 ms | 1.7 ms |

- Siftwake returned the fastest first page in 32 of the 41 queries; where it
  trails, by at most 0.17 ms.
- Ingest is about 2× slower and the disk footprint larger. Part of the
  difference is that Siftwake also keeps a substring (trigram) index, so the
  same database answers substring queries; the Tantivy and SQLite indexes in
  this run hold words only.
- Memory is the operating system's private commit for the whole benchmark
  process. Cold-cache and concurrent-load performance were not measured.

[Full report and configurations](docs/THREE-ENGINE-50K-20261128.md) ·
[Raw logs](docs/benchmarks/three-engine-20261128/)

<details>
<summary>Per-query results — first 50 results, median in milliseconds</summary>

| Query | Siftwake | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| olduğu | **0.88** | 0.93 | 2.83 |
| büyük | **0.84** | 1.18 | 3.05 |
| ayrıca | **0.69** | 0.88 | 2.49 |
| arasında | **0.81** | 1.00 | 2.84 |
| birlikte | **0.64** | 1.21 | 2.32 |
| sanat | **0.78** | 1.14 | 2.16 |
| görenler | 0.55 | **0.51** | 1.02 |
| millî | **0.58** | 0.87 | 1.36 |
| ikinci | **0.68** | 1.14 | 2.27 |
| toplam | **0.64** | 1.07 | 1.94 |
| isimli | **0.60** | 1.00 | 1.40 |
| öldürür | **0.80** | 1.13 | 1.56 |
| ölümü | **0.66** | 0.99 | 1.65 |
| akarsu | **0.58** | 0.76 | 1.20 |
| demokratik | **0.59** | 0.72 | 1.02 |
| çalışmalarıyla | **0.62** | 1.16 | 1.29 |
| üreticisi | **0.64** | 0.76 | 1.00 |
| joseph | **0.59** | 0.78 | 1.09 |
| leyla | **0.75** | 0.81 | 0.81 |
| protest | **0.73** | 1.17 | 1.78 |
| furlong | 0.14 | 0.10 | **0.09** |
| korkaklığa | **0.12** | 0.15 | 0.17 |
| ormanların | **0.83** | 1.05 | 1.37 |
| yanıklarda | 0.19 | **0.12** | 0.20 |
| külliyatı | **0.53** | 0.72 | 0.98 |
| timmy | **0.25** | 0.26 | 0.45 |
| yüklük | **0.15** | 0.18 | 0.23 |
| ilçesine köyleri | 0.57 | **0.43** | 0.93 |
| geldiği buldu | **1.09** | 2.14 | 3.21 |
| chicago studio | **0.63** | 0.80 | 1.21 |
| kısım dişli | **0.41** | 0.61 | 1.14 |
| güzeli zafer | 0.50 | **0.42** | 0.93 |
| İnternetten hazinem | 0.16 | **0.04** | 0.10 |
| oyuncudur atlanta | 0.29 | **0.20** | 0.42 |
| kendisine çıkacağını | **0.39** | 0.62 | 1.02 |
| ve | **1.01** | 2.99 | 11.16 |
| if | **0.70** | 1.19 | 1.86 |
| id | **0.81** | 1.33 | 2.74 |
| zx | **0.25** | 0.29 | 0.45 |
| qzxkvwnever | 0.08 | **0.03** | **0.03** |
| transubstantiationz | 0.09 | **0.02** | 0.04 |

</details>

## How it works

Each commit is written to a checksummed write-ahead log and then to an
immutable run: the documents plus their indexes (trigram postings, a sorted
word dictionary and per-field order caches). Background maintenance merges
small runs and reclaims replaced revisions while readers keep their snapshot
of the published runs. On open, Siftwake checks each run against a seal
written by an earlier full verification (or verifies it fully when the seal
is missing), replays the WAL, and verifies index blocks and documents as they
are read. `Check::Strict` verifies everything before `open` returns.

The application supplies extracted UTF-8 text (not raw PDF or DOCX bytes),
file watching and access control; `scope` is a data partition chosen by the
application.

## Status

0.2.0 is a pre-1.0 release; APIs and the on-disk format may still change,
with version checks and compatibility tests for every format change. Known
limits:

- Ingest is about 2× slower than Tantivy and SQLite FTS5 at the same commit
  size, and the disk footprint is larger.
- Opening a database takes ~25 ms warm against ~4–6 ms.
- The light WAL layer for very fast single updates is opt-in.
- One process owns a database directory; other processes use the JSON Lines
  interface of that process.

## Documentation

- [Getting started](docs/GETTING-STARTED.md): build, test and first use
- [Rust API](docs/API.md) and [CLI](docs/CLI.md)
- [Engine contracts](docs/ENGINE.md) and [limits](docs/ENGINE.md#limits)
- [Performance](docs/PERFORMANCE.md) and [release notes](docs/RELEASE-0.2.0.md)
- [Documentation index](docs/README.md) · [Brand guide](docs/BRAND.md)

Contributors: run `cargo fmt --check`, `cargo clippy --all-targets -- -D
warnings` and `cargo test --lib --tests`, and read [AGENTS.md](AGENTS.md)
before running corpus or performance tooling.

## License

MIT, see [LICENSE](LICENSE). The logo typography and its font license are
described in the [brand assets](assets/brand/README.md).
