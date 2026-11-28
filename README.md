<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/siftwake-logo-dark.svg">
  <img src="assets/brand/siftwake-logo.svg" alt="Siftwake" width="540">
</picture>

# Siftwake

**Document storage. Content search.**

An embedded document database and content search engine, written in Rust.

Siftwake combines indexed text and metadata, atomic updates and consistent
snapshot readers in a compact engine that runs directly inside your application.

**Current version — 0.2.0.** APIs may still change before 1.0.
[Release notes](docs/RELEASE-0.2.0.md) ·
[Version history](docs/VERSIONING.md)

## Why Siftwake

- **Fast interactive search.** First-page results, query cancellation, word,
  prefix and substring matching, and Turkish character normalization.
- **Documents with structure.** Scoped keys, JSON metadata, links and
  atomic updates with conflict detection.
- **Streaming ingestion.** Feed documents incrementally while the engine builds
  indexes and manages background maintenance.
- **Consistent reads during updates.** Snapshot readers keep a committed view
  while the writer processes incoming changes.

The storage engine, WAL, recovery, immutable segments and indexes are implemented
in this repository. The runtime uses general serialization and checksum
libraries. Separate tools under `tools/` contain benchmark comparators.

## Start locally

The manifest targets Rust 1.89 or newer. Build and validation instructions are
in [Getting started](docs/GETTING-STARTED.md).

```powershell
cargo build --release --bin siftwake
.\target\release\siftwake.exe data/mydb --stdio
```

Send one UTF-8 JSON request per line. For example, insert a document and search
its content.

```json
{"op":"commit","mutations":[{"op":"put","guard":{"kind":"missing"},"document":{"key":{"scope":"shared","collection":"documents","id":"readme"},"title":"Project notes","text":"An embedded document search engine","fields":{},"links":[]}}]}
{"op":"search","query":{"scope":"shared","collection":"documents","text":"document engine","limit":50}}
```

For embedded applications, use the Rust API. The CLI and the C ABI use the same
streamed `commit`. [Getting started](docs/GETTING-STARTED.md) ·
[Rust API](docs/API.md) · [CLI](docs/CLI.md)

## Design

| Area | Contract |
| --- | --- |
| Identity | A unique `(scope, collection, id)` key |
| Writes | Atomic batches with optional existence or version guards |
| Search | AND terms across title and text as words, prefixes (default) or substrings; key order or a declared integer field |
| Totals | Exact count or a fast first page with a proved lower bound |
| Readers | Consistent snapshots with pinned storage |
| Recovery | Checksummed source records and WAL replay |
| Maintenance | Background compaction and revision reclamation with host polling |

Applications provide extracted UTF-8 text, file watching and user authorization.
Siftwake's scope field is an application-supplied data partition.

## Benchmarks

**Faster first pages than Tantivy and SQLite FTS5 in 32 of 41 word-start
queries, at less than half of Tantivy's ingest memory.** Same session, same
harness, same 50,000 Turkish cap200k documents, streamed ingest with 500
documents per commit, 28 November 2026.
[Configurations and complete results](docs/THREE-ENGINE-50K-20261128.md)

| Measurement | Siftwake 0.2.0 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results, sum of medians | **22.8 ms** | 32.9 ms | 63.8 ms |
| 41 queries, exact count + 50 results, sum of medians | **26.0 ms** | 36.9 ms | 97.9 ms |
| Same with large documents (2–32 MiB) in the results | **270.5 ms** | 782.0 ms | 943.9 ms |
| Ingest + maintenance, two runs | 20.4–21.5 s | **10.0–10.2 s** | 10.7–10.8 s |
| Retained disk after maintenance | 270.5 MB | **128.4 MB** | 223.3 MB |
| Ingest peak private commit | 18.0–20.6 MiB | 42.4–43.2 MiB | **17.8 MiB** |
| Idle private commit | 2.3 MiB | 1.0–1.1 MiB | **0.8 MiB** |
| Warm open to first result, p50 | 26.0 ms | 6.1 ms | **5.2 ms** |
| Single update until visible, p50 (opt-in light WAL) | 34.1 ms (**1.6 ms**) | 42.9 ms | 1.7 ms |
| 32 MiB document: commit / engine peak share | **0.70 s / 38 MiB** | 0.82 s / 250 MiB | 1.10 s / 141 MiB |

Queries use word-start matching (the default), full documents and key order;
every page of every engine was checked against an independent model.
Siftwake also keeps its substring (trigram) index, so the same database answers
substring queries too; the Tantivy and SQLite indexes in this run hold words
only, which is part of the ingest and disk difference. Private commit is the
OS process measurement. Siftwake ingest is about 2× slower than
both, and its disk footprint is 2.1× Tantivy's; see
[open work](docs/OPEN-WORK.md).

<details>
<summary>All 41 warm queries — first 50 results, median in milliseconds</summary>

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

[Three-engine report](docs/THREE-ENGINE-50K-20261128.md) ·
[Commit size](docs/COMMIT-SIZE-50K-20261128.md) ·
[Earlier results](docs/PERFORMANCE.md#earlier-results)

Cold-cache results use the 50k churn layout of 15 November and measure
open-start to the first 50 `olduğu` results.

| Cold-cache measurement | Siftwake | SQLite FTS5 trigram | Tantivy |
| --- | ---: | ---: | ---: |
| Open to first result, two trials | 885–909 ms | 6,663–6,696 ms | — |

The Tantivy cold-cache result is unmeasured; the 0.2.0 engine has not been
cold-measured.
[Cold-cache evidence](docs/COLD-OPEN-PAIRED-50K-20261115.md)

Use Siftwake through its Rust API or local JSON Lines process in desktop tools,
local services and document-search applications. Follow ongoing development
in the [roadmap](docs/OPEN-WORK.md).

## Documentation

[Documentation index](docs/README.md) · [Engine contracts](docs/ENGINE.md) ·
[Limits](docs/ENGINE.md#limits) ·
[Brand guide](docs/BRAND.md) · [Historical engineering notes](docs/ARCHITECTURE.md) ·
[Archived development README](docs/README-FDB-HISTORY.md)

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --lib --tests
```

Read [AGENTS.md](AGENTS.md) before running corpus or performance tooling.

The Cargo manifest declares the MIT license. Logo typography and its font
license are documented in the [brand assets](assets/brand/README.md).
