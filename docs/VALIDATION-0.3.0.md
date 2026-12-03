# Siftwake 0.3.0 validation

Validated on 3 December 2026, Windows 11/MSVC, Rust 1.99.0, default build.
Log: [`benchmarks/release-0.3.0/checks.log`](benchmarks/release-0.3.0/checks.log).

| Check | Result |
| --- | --- |
| `cargo fmt --check` | Passed |
| `cargo clippy --locked --all-targets -- -D warnings` | Passed |
| `cargo test --lib --tests` | 323 passed, 0 failed, 22 ignored |
| `cargo test --locked -p siftwake-capi` | 8 passed, 0 failed, 1 ignored |
| `cargo test --locked --doc` | 0 passed, 1 ignored |
| `cargo build --locked --release --bin siftwake` | Passed |
| `capi`: `cargo build --release` | Passed |
| CLI smoke test: README `commit` and `search` requests, `Word` match, `stats` | Expected results (`kitap` as a word: no hit; `raporlar`: one hit) |
| Comparison harness (`tools/native_tantivy`: Siftwake, Tantivy and SQLite FTS5 arms) | Release build passed; full three-engine run passed its oracle ([report](THREE-ENGINE-50K-20261203.md)) |
| SQLite comparator (`tools/native_sqlite`) | `cargo check` passed |
| 0.2.0 database opened by 0.3.0, 50k | Opens; every document verified; every page equal to the model; slow until one maintenance ([report](UPGRADE-020-50K-20261203.md)) |
| 0.3.0 database opened by 0.2.0, 50k | Refused with `Corrupt`; files unchanged; verified by 0.3.0 afterwards |
| Local links in 13 documents | 107 links and anchors resolved |
| Lockfile | Only the `siftwake` and `siftwake-capi` versions changed |

The test set includes process-kill and reopen during commits, merges,
reclamation, derived cache builds and publication; torn WAL frames; damaged
runs, seals, dictionaries, gram files and compressed bodies; 0.1 fixture
compatibility; every write × state × open × read entry point against an
independent model (`tests/paths.rs`); `Match` modes against a brute-force
model; mapped dictionary reads refusing truncation while a database is open.
Ignored cases are subprocess helpers and long diagnostic workloads.

Not run for this record: a Linux build (the `x86_64-unknown-linux-gnu`
standard library is not installed on this machine; mapped reads are
Windows-only and Linux keeps positional reads), the RAM text probe
(`tools/ram_text_probe`), cold cache and concurrent load.

[Release notes](RELEASE-0.3.0.md) · [Version map](VERSIONING.md)
