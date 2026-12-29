# Siftwake documentation

Siftwake `0.4.1` is an embedded document database and content search
engine. The Cargo package, Rust crate and executable are named `siftwake`.

| Start here | Purpose |
| --- | --- |
| [Getting started](GETTING-STARTED.md) | Build, embed, insert and query |
| [Rust API](API.md) | Updates, snapshots, cancellation and maintenance |
| [CLI](CLI.md) | JSON Lines operations and process behavior |
| [Engine contracts](ENGINE.md) | Storage, ordering, recovery and limits |
| [API map](API-MAP.md) | Every public function and option on one page (Turkish) |
| [Paths](PATHS.md) | Default write, open and read paths and the tests that cover them |
| [Performance](PERFORMANCE.md) | Current measured results and their limits |
| [Open work](OPEN-WORK.md) | Outstanding measurements and improvements |

| Project identity | Purpose |
| --- | --- |
| [Brand guide](BRAND.md) | Positioning, logo, colors and typography |
| [Brand files](../assets/brand/README.md) | SVG, PNG, ICO and size-specific icons |
| [Versioning](VERSIONING.md) | Public version and historical local tag mapping |
| [Release notes 0.4.1](RELEASE-0.4.1.md) | C# library, smaller files, faster common words and number filters, C ABI 11 |
| [Release notes 0.4.0](RELEASE-0.4.0.md) | Relevance ranking, light commits by default, commits of any size, smaller files, C ABI 9 |
| [Release notes 0.4.0-beta.3](RELEASE-0.4.0-beta.3.md) | Pre-release: few open files on Linux, one file for everything on request, faster counts and relevance searches, shorter maintenance, C ABI 8 |
| [Release notes 0.4.0-beta.2](RELEASE-0.4.0-beta.2.md) | Pre-release: smaller files, faster loads and searches, commits of any size |
| [Release notes 0.4.0-beta.1](RELEASE-0.4.0-beta.1.md) | Pre-release: relevance ranking, light commits by default, C ABI 7 |
| [Release notes 0.3.6](RELEASE-0.3.6.md) | Steadier writes, faster hard searches, less memory while open, C ABI 6 |
| [Release notes 0.3.5](RELEASE-0.3.5.md) | Faster small commits, far fewer long pauses while writing |
| [Release notes 0.3.4](RELEASE-0.3.4.md) | Pre-release: safer after power loss and on full disks, backup, recovery, full check, C ABI 5 |
| [Release notes 0.3.3](RELEASE-0.3.3.md) | Faster search while writing, damaged caches repaired beside searches, C ABI 4 |
| [Release notes 0.3.2](RELEASE-0.3.2.md) | Smaller disk, less memory for large documents, faster mtime order |
| [Release notes 0.3.1](RELEASE-0.3.1.md) | C ABI 2 search flags and the host maintenance fix |
| [Release notes 0.3.0](RELEASE-0.3.0.md) | Changes since 0.2.0, measured results and limits |
| [Validation 0.3.0](VALIDATION-0.3.0.md) | Build, tests and checks for this release |
| [Release notes 0.2.0](RELEASE-0.2.0.md) | Changes since the preview |
| [Three engines, 50k](THREE-ENGINE-50K-20261225.md) | Siftwake, Tantivy and SQLite FTS5 in one session and harness |
| [Preview release notes](RELEASE-0.1.5-preview.md) | Identity, interfaces and limits of 0.1.5-preview |

## Engineering evidence

[Architecture history](ARCHITECTURE.md) records earlier implementation stages.
[The archived FDB README](README-FDB-HISTORY.md) preserves the development
timeline. Historical defaults and version numbers describe the recorded stage.
The contracts in [Engine contracts](ENGINE.md) describe the current release.

- [Background reclamation default](BACKGROUND-RECLAIM-DEFAULT-50K-20261112.md)
- [WAL prefix publication oracle](WAL-PREFIX-PUBLICATION-ORACLE-20261114.md)
- [Motor-only RAM](RECLAIM-MOTOR-ONLY-RAM-50K-20261114.md)
- [Cold open against SQLite](COLD-OPEN-PAIRED-50K-20261115.md)
- [Same-session Tantivy comparison](TANTIVY-COMPARISON-50K-20261116.md)

The Rust model in [model.rs](../src/model.rs), the public exports in
[lib.rs](../src/lib.rs) and the CLI request enum in [main.rs](../src/main.rs)
define the implemented interfaces.
