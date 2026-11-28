# Siftwake 0.2.0 validation

Validated on 28 November 2026, Windows 11/MSVC, Rust 1.99.0, default build
(the engine has no optional features any more).

| Check | Result |
| --- | --- |
| `cargo fmt --check` | Passed |
| `cargo clippy --locked --all-targets -- -D warnings` | Passed |
| `cargo test --locked --lib --tests` | 305 passed, 0 failed, 21 ignored |
| `cargo test --locked -p siftwake-capi` | 8 passed, 0 failed, 1 ignored |
| `cargo test --locked --doc` | 0 passed, 1 ignored |
| `cargo build --locked --release --bin siftwake` | Passed |
| CLI smoke test: README `commit` and `search` requests, `Word` match, `stats` | Expected results; `stats` has no `resident_*` fields |
| Comparison harness (`tools/native_tantivy`: Siftwake, Tantivy and SQLite FTS5 arms) | Release build passed; full three-engine run passed its oracle ([report](THREE-ENGINE-50K-20261128.md)) |
| SQLite comparator (`tools/native_sqlite`) | `cargo check` passed |
| Local links in 13 public documents | 115 links and anchors resolved |
| Lockfile | Only the `siftwake` and `siftwake-capi` versions changed |

The test set includes process-kill and reopen during commits, merges,
reclamation, derived cache builds and publication; torn WAL frames; damaged
runs, seals and caches; 0.1 fixture compatibility; every write × state × open
× read entry point against an independent model (`tests/paths.rs`); `Match`
modes against a brute-force model; SWWRD002/SWWRD004 dictionaries being
ignored and rebuilt; recorded commit runs being byte-identical to runs built
from their read-back source. Ignored cases are subprocess helpers and long
diagnostic workloads.

Not run for this record: the RAM text probe (`tools/ram_text_probe`), cold
cache and concurrent load. The 50k comparisons are recorded in their own
reports ([Performance](PERFORMANCE.md)).

[Release notes](RELEASE-0.2.0.md) · [Version map](VERSIONING.md)
