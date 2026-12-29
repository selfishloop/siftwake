# Versioning

The first Siftwake public preview is **0.1.5-preview**. The user selected
this version on 17 November 2026 and authorized renumbering local historical
tags before creating the GitHub repository.

## Historical mapping

The repository had one release tag, `v0.4.0`, pointing to `a2d9e08`.
It becomes `v0.1.4`. Earlier tags in the table are retrospective names
for selected development checkpoints.

| New tag | Commit | Development checkpoint |
| --- | --- | --- |
| `v0.1.0` | `b63a113` | Initial engine snapshot |
| `v0.1.1` | `42116f7` | Measured low-memory checkpoint |
| `v0.1.2` | `8b90c11` | Bounded engine profile promoted to defaults |
| `v0.1.3` | `51f96e2` | Snapshot readers and bounded commits |
| `v0.1.4` | `a2d9e08` | Background reclaim release, formerly `v0.4.0` |
| `v0.1.5-preview` | Branding and documentation release commit | Siftwake identity and public preview |
| `v0.2.0` | Release commit | Word dictionary, word/prefix matching, sealed open, one search and one commit API |
| `v0.3.0` | Release commit | Commit-time word dictionaries, LZ4 document bodies, mapped reads on Windows |
| `v0.3.1` | Release commit | C ABI 2 search flags; host maintenance waits for derived caches |
| `v0.3.2` | Release commit | Shared payload dictionary, SWWRD005 word blocks, large documents in pieces, lazy mtime order |
| `v0.3.3` | Release commit | Faster search while writing, repair of damaged caches, C ABI 4 |
| `v0.3.4` | Pre-release commit | Safer after power loss and on full disks, backup, recovery and full check, C ABI 5 |
| `v0.3.5` | Release commit | Faster small commits, far fewer long pauses while writing |
| `v0.3.6` | Release commit | Steadier writes, faster hard searches, less memory while open, C ABI 6 |
| `v0.4.0-beta.1` | Pre-release commit | Relevance ranking, light commits by default, faster common-word searches, C ABI 7 |
| `v0.4.0-beta.2` | Pre-release commit | Smaller files, faster loads and relevance searches, commits of any size |
| `v0.4.0-beta.3` | Pre-release commit | Few open files on Linux, one file for everything on request, faster counts and relevance searches, shorter maintenance, C ABI 8 |
| `v0.4.0` | Release commit | The betas, large files merge by themselves, shorter commits beside merges, C ABI 9 |
| `v0.4.1` | Release commit | C# library and NuGet package, smaller files for short documents, faster common words and number filters, files named `.swdb`, C ABI 11 |

Historical commit contents keep their original package versions. Reports,
fixture names, source hashes and format markers retain their recorded identity.
The new tags establish the Siftwake sequence retrospectively.

## Current names

| Surface | Name |
| --- | --- |
| Product and repository identity | Siftwake |
| Current version | `0.4.1` |
| Cargo package, crate and CLI | `siftwake` |
| Local application dependency | `siftwake = { path = "../siftwake" }` |
| Source and cache format identifiers | Existing FDB/MAN/SEG/MET identifiers |

The package, Rust import, CLI, importer and Python client use the Siftwake name.
Registry publication is a separate distribution step.

## Release policy

Releases before 1.0 may change the public API; release notes list breaking
changes. A patch number records the
selected project milestone, while storage format versions are independent.
Compatibility and migration tests accompany changes to persistent formats.

`VALIDATION-0.2.md`, `VALIDATION-0.3.md` and `VALIDATION-0.3.1.md` are
historical FDB engineering stages, not Siftwake releases. The Siftwake 0.3.0
record is `VALIDATION-0.3.0.md` (0.2.0: `VALIDATION-0.2.0.md`). Siftwake 0.3.1 has
no separate validation file because that name is taken; its checks are in
`RELEASE-0.3.1.md` and `CAPI-50K-20261205.md`; 0.3.2 to 0.3.6 likewise in their release notes.

This renumbering applies to local tags. The repository had no configured
remote when the mapping was prepared.
