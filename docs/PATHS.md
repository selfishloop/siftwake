# Write, open and read paths

Which code path each public call takes, which one is the default, and which
tests exercise it. Update this file with every change to a path.
All public functions and options on one page: [API-MAP.md](API-MAP.md).

State: commit `134217d` (28 November 2026). The cleanup that led here is in
[PATHS-PLAN-20261127.md](PATHS-PLAN-20261127.md) and
[PATHS-20261127.md](PATHS-20261127.md).

## Writes

| Path | Selected by | What it does | Default |
| --- | --- | --- | --- |
| **Streamed commit to a run** | `commit(...)` | Streams the mutations into a synced WAL frame, writes one run per commit, publishes the manifest; merges run in the background | **Yes.** CLI, C ABI, `siftwake-import-sdb` and `commit_chunked` all use it |
| Streamed commit to the light WAL layer | `Options::streamed_wal_layer = true` and the commit is small: ≤128 mutations, ≤8 MiB, ≤2,048 layer keys, WAL ≤64 MiB | The synced WAL frame is the commit; the layer is written as a run later by `flush` or maintenance. A larger commit takes the run path | No (opt-in) |
| Chunked commit | `commit_chunked(...)` | Splits the input into chunks of ≤32 mutations / 512 KiB and calls `commit` per chunk. Not atomic | Separate helper, no write path of its own |

`commit` limits: 1–10,000 mutations, documents ≤32 MiB, WAL frame ≤64 MiB,
key strings ≤1 MiB, index-builder estimate ≤4 MiB (24 MiB with large
documents). See [API](API.md#updates-and-atomic-batches).

Removed in the cleanup: the owned commit and the in-memory delta
(`commit_owned`, `docs`, the in-memory index). `max_delta_keys` and
`max_delta_bytes` now only bound the light WAL layer.

At open, WAL frames after the last published run are replayed into the light
WAL layer, whatever `streamed_wal_layer` says.

## Open

| `Check` | Selected by | At open | On read |
| --- | --- | --- | --- |
| **`Sealed`** | Default | Source length and manifest identity, index header/footer, per-run seal | Index blocks, term pages, document checksum and identity |
| `Strict` | `Check::Strict`, CLI `--strict` | Full source CRC/native check, full index CRC, directory and record metadata | Document checksum and identity |

A missing, stale or damaged seal opens that run strictly and writes a new
seal. Removed in the cleanup: `Check::Deferred` and `record_reads`.

## Reads

`Database::search`, `Database::search_cancellable`, `Snapshot::search` and
`Snapshot::search_cancellable` all go through `search_routed`. The token only
adds cooperative cancellation checks; the paths and limits are the same.

| Query | Path | Code |
| --- | --- | --- |
| `Sort::Key`, `Count::Fast`, offset 0, limit 1..200 (the default query) | First page: serial first candidates, then at most 4 workers | `search_first_mode` |
| `Sort::Key`, offset + limit ≤ 4,096, any other count/offset | Exact count, grouped page reads | `search_exact` → `grouped_slots_page` |
| `Sort::Key`, offset + limit > 4,096 | Exact count, direct page reads | `search_exact` → `direct_slots_page` |
| `Sort::Field`, `Count::Fast`, offset 0, limit 1..200 | Field order; a run without its order cache is ranked exhaustively | `search_ranked` |
| `Sort::Field` with `Count::Exact`, or a field not in `Options::sorted_fields` | `Invalid` | `search_routed` |
| `Sort::Relevance`, limit 1..1,000, offset + limit ≤ 4,096 | Best score first, equal scores by key; from the counts in the word dictionaries, documents without one are read | `search_relevance` |

Inside each run, terms made of letters and digits are found through the word
dictionary (SWWRD003, when the run has one: `Word`/`Prefix` ≥2 characters,
`Substring` ≥3), other terms through trigrams or short-term coverage;
candidates that need it are checked against the document text. The light WAL
layer is searched next to the runs.

Cancellation is checked every 256 candidates of a run's scan, every 64 heap
steps and between page reads. The C ABI searches through
`Snapshot::search_cancellable`.

### Diagnostics only (`siftwake::diag`)

Not used by applications; kept for measurements and tests.

| Call | Path |
| --- | --- |
| `search_first_with_execution` and its cancellable form | First page with explicit workers and read settings |
| `search_direct_slots`, `search_grouped_slots` | One exact read path, forced |
| `DiagnosticSnapshot::search_with_waits` | Snapshot read with its writer waits |
| `repack_index_cache` | SEG05 cache repack; a test tool, the engine writes SEG06 |
| merge, revision reclamation, cache preparation, per-session option switches | Maintenance steps one at a time |

## Maintenance

| Call | What it does |
| --- | --- |
| `poll_maintenance(budget)` | One step between writes |
| `maintain_idle()` | Flush the light layer, merge, publish, seal, collect obsolete files, start derived cache builds |
| `wait_for_derived_indexes()` | Wait for word dictionaries and order caches |
| `flush()` | Write the light WAL layer as a run now |
| `check_integrity()` | Full integrity pass |

## What the tests exercise

Default profile: 301 passed, 22 ignored (subprocess helpers and long runs).
C ABI: 8 passed, 1 ignored.

| Path | Tests |
| --- | --- |
| **Every writer × state × open × read entry point** | [tests/paths.rs](../tests/paths.rs): `commit`, `commit` with the light layer and `commit_chunked`; right after writing, after maintenance, reopened `Sealed` and `Strict`; the four search calls; first page, exact counts, offsets above 4,096, field order, every `Match`, both `Hits`. Each page must equal an independent model |
| `Match` modes | [tests/matching.rs](../tests/matching.rs): against a brute-force model, default `commit` and `search` |
| Search routing | [tests/search_api.rs](../tests/search_api.rs): every path `search` chooses returns the same page |
| Field order | [tests/sorted_fields.rs](../tests/sorted_fields.rs), [tests/mtime_order.rs](../tests/mtime_order.rs) |
| Open options and checks | [tests/options.rs](../tests/options.rs), `src/engine/sealed_tests.rs`, `src/engine/options_tests.rs` |
| Streamed commit, WAL, corruption | [tests/streamed_transactions.rs](../tests/streamed_transactions.rs), [tests/disk.rs](../tests/disk.rs) |
| Light WAL layer | `src/engine/light_flush/tests.rs`, `src/engine/snapshot/mask_tests.rs`, `src/engine/snapshot/publication_oracle.rs`, [tests/engine.rs](../tests/engine.rs) |
| Limits and large documents | [tests/large_documents.rs](../tests/large_documents.rs) (also `commit_chunked` and the light layer), [tests/write_budget.rs](../tests/write_budget.rs) |
| Run formats and caches | [tests/segments.rs](../tests/segments.rs), [tests/compressed_postings.rs](../tests/compressed_postings.rs), [tests/compact_cache.rs](../tests/compact_cache.rs), [tests/native_binary.rs](../tests/native_binary.rs), 0.1 fixtures |
| Derived caches | [tests/derived_indexes.rs](../tests/derived_indexes.rs), [tests/word_dictionary.rs](../tests/word_dictionary.rs) |
| Cancellation | `exact_search_stops_at_cancellation_on_grouped_and_direct_pages` and the first-page cancellation tests in `src/engine/first.rs` |
| Interruption, corruption, process kill | Subprocess kill tests during commit, merge, reclamation, derived builds and publication; torn WAL frames; damaged runs, seals and caches (in `src/engine/*tests*` and `tests/`) |
| C ABI | `capi/src/tests.rs` |

### Not covered

- How quickly a search stops after `cancel()`: tests check that it stops,
  not the latency.
- Concurrent writers and readers under load: snapshot tests run threads, but
  no load measurement exists.
- The C ABI is not part of `tests/paths.rs`; its tests use their own queries.
