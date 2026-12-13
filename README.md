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

**0.3.1** · MIT license · APIs may still change before 1.0 ·
[Release notes](docs/RELEASE-0.3.1.md)

## Highlights

- **Search as you type.** Word-start matching by default: `kitap` finds
  *kitaplarımızdan*, `ankara` finds *Ankara'nın*. Whole-word and substring
  matching are one option away. Unicode lowercase and Turkish folding
  (`İ/ı → i`, `ş → s`, `ğ → g`, …) are built in.
- **Fast first pages.** A first page returns as soon as it is full, with a
  proved lower bound on the total ("50+"). Exact counts, key order or an
  integer field such as `mtime`, and cancellation are part of the query.
- **Small memory footprint.** About 25 MiB peak while ingesting 50,000
  documents, about 1 MiB idle, about 19 MiB to commit a 32 MiB document
  (the largest allowed; on `main`, 33 MiB in 0.3.1).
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
siftwake = { git = "https://github.com/selfishloop/siftwake", tag = "v0.3.1" }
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
| 41 queries, first 50 results (sum of medians) | **19.4 ms** | 34.6 ms | 64.9 ms |
| 41 queries, exact count + 50 results | **23.0 ms** | 37.9 ms | 98.3 ms |
| Same, with 2–32 MiB documents in the results | **255 ms** | 975 ms | 998 ms |
| Whole-word matching, first 50 results | **17.1 ms** | 29.5 ms | 35.7 ms |
| Ingest + maintenance, two runs | 10.5 s | 9.4–12.4 s | 10.8–13.6 s |
| Commit of 500 documents (p50) | **65–70 ms** | 89–124 ms | 94–118 ms |
| Disk after maintenance | 169.6 MB | **128.4 MB** | 223.3 MB |
| Open to first result (p50) | **5.3 ms** | 6.4 ms | 5.5 ms |
| Single update until searchable (p50) | 30.2 ms, 1.9 ms with the light WAL | 44.7 ms | **2.1 ms** |
| Maintenance after 2–32 MiB documents | 984–1,011 ms | 4.3–4.8 ms ¹ | 713–753 ms |

Memory, private commit of the benchmark process (MiB):

| | Siftwake 0.3.0 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Peak while ingesting 50,000 documents | 24.7–25.0 | 42.5–43.9 | **17.8** |
| Idle after open | 1.1 | 1.0 | **0.8** |
| After the 41-query run | **47.5** | 53.8 | 49.0 |
| Committing an 8 MiB document (engine's share) | **9.5** | 77.5 | 45.8 |
| Committing a 32 MiB document (engine's share) | **33.0** | 250.3 | 141.5 |

- Siftwake returned the fastest first page in all 41 queries, with word-start
  and with whole-word matching.
- Ingest times moved between the two runs on every engine this session; the
  ingest order is not settled by this run.
- ¹ Tantivy had no merge left to run at this step; SQLite runs `optimize`.
  Siftwake's maintenance after the large documents peaked at 34.8 MiB in
  0.3.0; on `main` it reads large documents in 64 KiB pieces and peaks at
  6.2–6.3 MiB (C ABI `tick`: 7.4 MiB; Tantivy 3.5, SQLite 3.4–3.5)
  ([report](docs/MAINTAIN-STREAM-50K-20261213.md)).
- Siftwake also keeps a substring index (trigrams over its dictionary words),
  so the same database answers substring queries; the Tantivy and SQLite
  indexes in this run hold words only.
- Memory figures include the harness's own share. The engine's share of a
  commit is its peak minus the memory after the document was built. On
  `main` the 32 MiB commit takes 18.3–18.5 MiB (C ABI: 18.7–18.8, 65 in
  0.3.1): large documents are staged and copied in pieces, and the C ABI
  commits from the caller's packet
  ([report](docs/BORROWED-COMMIT-50K-20261213.md)).
  Cold-cache, concurrent-load and Linux performance were not measured.

[Full report, memory per phase and configurations](docs/THREE-ENGINE-RAM-50K-20261203.md) ·
[Raw logs](docs/benchmarks/three-engine-ram-20261203/)

<details>
<summary>Per-query results — first 50 results, median in milliseconds</summary>

| Query | Siftwake | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| olduğu | **0.85** | 1.07 | 2.82 |
| büyük | **0.84** | 1.21 | 3.08 |
| ayrıca | **0.67** | 0.87 | 2.48 |
| arasında | **0.77** | 0.95 | 2.81 |
| birlikte | **0.69** | 1.27 | 2.34 |
| sanat | **0.75** | 1.14 | 2.25 |
| görenler | **0.38** | 0.56 | 1.01 |
| millî | **0.46** | 0.91 | 1.39 |
| ikinci | **0.68** | 1.12 | 2.26 |
| toplam | **0.66** | 1.20 | 1.99 |
| isimli | **0.53** | 0.93 | 1.56 |
| öldürür | **0.62** | 1.51 | 1.46 |
| ölümü | **0.58** | 1.04 | 1.69 |
| akarsu | **0.46** | 0.71 | 1.10 |
| demokratik | **0.44** | 0.83 | 1.06 |
| çalışmalarıyla | **0.54** | 1.14 | 1.38 |
| üreticisi | **0.41** | 0.67 | 0.89 |
| joseph | **0.48** | 0.92 | 1.24 |
| leyla | **0.45** | 0.70 | 1.11 |
| protest | **0.66** | 1.61 | 1.89 |
| furlong | **0.06** | 0.07 | 0.12 |
| korkaklığa | **0.07** | 0.16 | 0.18 |
| ormanların | **0.60** | 1.07 | 1.39 |
| yanıklarda | **0.08** | 0.12 | 0.19 |
| külliyatı | **0.42** | 0.77 | 0.98 |
| timmy | **0.18** | 0.34 | 0.34 |
| yüklük | **0.11** | 0.18 | 0.21 |
| ilçesine köyleri | **0.35** | 0.41 | 0.95 |
| geldiği buldu | **1.13** | 2.21 | 3.56 |
| chicago studio | **0.54** | 0.88 | 1.55 |
| kısım dişli | **0.37** | 0.62 | 0.95 |
| güzeli zafer | **0.30** | 0.52 | 0.94 |
| İnternetten hazinem | **0.05** | **0.05** | 0.07 |
| oyuncudur atlanta | **0.17** | 0.18 | 0.44 |
| kendisine çıkacağını | **0.33** | 0.66 | 1.09 |
| ve | **0.97** | 2.91 | 11.01 |
| if | **0.66** | 1.30 | 1.93 |
| id | **0.83** | 1.41 | 2.78 |
| zx | **0.22** | 0.30 | 0.36 |
| qzxkvwnever | **0.02** | 0.03 | 0.05 |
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

0.3.1 is a pre-1.0 release; APIs and the on-disk format may still change,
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
- [Performance](docs/PERFORMANCE.md) and [release notes](docs/RELEASE-0.3.1.md)
- [Documentation index](docs/README.md) · [Brand guide](docs/BRAND.md)

Contributors: run `cargo fmt --check`, `cargo clippy --all-targets -- -D
warnings` and `cargo test --lib --tests`, and read [AGENTS.md](AGENTS.md)
before running corpus or performance tooling.

## License

MIT, see [LICENSE](LICENSE). The logo typography and its font license are
described in the [brand assets](assets/brand/README.md).
