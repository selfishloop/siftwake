# Siftwake 0.3.1

A fix and C ABI release on top of 0.3.0. The on-disk format and the Rust API
are unchanged; 0.3.0 databases open as they are.

## Fixed

- **Host-driven maintenance stopped before derived caches existed.**
  `poll_maintenance` (C ABI `sw_tick`) started the per-run gram file and the
  mtime order cache, but did not count them as pending work. A host that
  ticks until `IDLE` stopped while the build was still running, so the caches
  were never written. Substring queries then scanned documents, and mtime
  order read every hit's fields. Now a running build, or a run missing a
  cache that maintenance would build, reports `PENDING`.
  - `maintain_idle` and `wait_for_derived_indexes` were not affected.
  - Measured through the DLL on the 50k corpus (warm cache, 2 blocks):

| C ABI, 50k | 0.3.0 | 0.3.1 |
| --- | ---: | ---: |
| Substring, 37 queries after maintenance | 1,480 ms | **37 ms** |
| Substring, mtime descending (sum of medians) | 2,292 ms | **59 ms** |
| Prefix, mtime descending | 952 ms | **64 ms** |
| Word, mtime descending | 584 ms | **66 ms** |
| Open to first result, p50 | 70.0 ms | **12.5 ms** |
| Maintenance until `IDLE` | 2.2–2.7 s | 3.2–3.5 s |
| Disk after maintenance | 159.5 MB | 166.1 MB |

  The extra maintenance time and disk are the caches that are now built.

## C ABI 2

`sw_abi_version()` returns 2. New `sw_content_search` flags (existing calls
with flags 0 or `SW_CONTENT_ONLY` behave as before):

- Matching: `SW_MATCH_PREFIX` (word start), `SW_MATCH_WORD` (whole word);
  neither selects substring.
- Order: `SW_ORDER_MTIME_DESC`, `SW_ORDER_MTIME_ASC`; neither selects key
  order.
- Both bits of a pair, or an unknown bit, return `SW_INVALID_ARG`.
- Shortest term: 3 characters for substring, 1 for word and prefix.

See [`capi/README.md`](../capi/README.md) and
[`siftwake_capi.h`](../capi/include/siftwake_capi.h).

## Substring against Tantivy

Engine level (Rust API), 50k corpus, 41 queries, 12 samples, warm cache, 2
blocks; every page checked against an independent model. Tantivy 0.27.0 with
a trigram tokenizer. SQLite FTS5 has no substring index and is not included.

| Sum of per-query medians | Siftwake 0.3.1 | Tantivy 0.27.0 |
| --- | ---: | ---: |
| Substring, first page | **119–180 ms** | 2,753–3,621 ms |
| Substring, exact count | **947–1,250 ms** | 13,994–18,333 ms |
| Load peak private commit | **22.5–23.7 MiB** | 38.0–38.3 MiB |
| Disk | 169.6 MB | **137.8 MB** |

Siftwake was faster on 39/41 first pages and 41/41 exact counts.

## Checks

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`.
- `cargo test --workspace --no-fail-fast`, Windows x64.
- New engine test: `poll_maintenance` reports `IDLE` only after every run
  has its gram file and order cache, also after reopen. It fails with the fix
  reverted.
- C ABI tests check every matching mode and order against a model, after
  ticks and after reopen.

## Known limits

- mtime order is still 3–20× slower than key order for frequent terms.
- Maintenance after very large documents peaks at ~34 MiB private commit.
- Not measured: cold cache, concurrent load, Linux (no Linux build yet), more
  than 50k documents, mtime order against Tantivy.

Report: [CAPI-50K-20261205.md](CAPI-50K-20261205.md) ·
[Release notes 0.3.0](RELEASE-0.3.0.md)
