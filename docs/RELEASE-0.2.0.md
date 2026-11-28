# Siftwake 0.2.0

The first release after the 0.1.5-preview. The engine gained a word
dictionary, word and prefix matching and a sealed fast open; the public API
was reduced to one `open`, one `commit` and one `search`. Releases before 1.0
may still change the API.

## Highlights

- **Word and prefix matching.** `Query::matching` is `Word`, `Prefix` (the
  new default) or `Substring`. A word is a run of letters and digits in the
  folded text, so "kitap" finds "kitaplarımızdan" and "en-büyük" holds the
  words "en" and "büyük".
- **Word dictionary per run (SWWRD003).** Terms made of letters and digits are
  answered from a sorted on-disk dictionary; other terms use trigrams. The
  dictionary is a derived cache, built in the background after maintenance.
- **One search.** `search(&query)` and `search_cancellable(&query, &token)`
  on `Database` and `Snapshot`. The query declares the order (`Sort::Key`,
  `Sort::Field`), the count (`Count::Fast` for a first page with a proved
  lower bound, `Count::Exact`) and the hits (`Hits::Full`, `Hits::Keys`).
- **Field order.** Integer fields listed in `Options::sorted_fields` (default
  `["mtime"]`, at most 8) can sort results; maintenance keeps an order cache
  per run.
- **Sealed open by default.** `Check::Sealed` opens runs from their seals and
  verifies index blocks and documents on read; `Check::Strict` keeps the full
  check before `open` returns.
- **One commit.** `commit` streams 1–10,000 mutations into a synced WAL frame
  and writes a run; documents up to 32 MiB on every path. `commit_chunked`
  splits larger inputs into non-atomic chunks.
- **C ABI v1** (`capi`, `sw_content_*`): a Windows x64 DLL for content search
  from C and .NET P/Invoke.
- **Smaller and faster writes.** SEG06 packed postings, a bounded-memory
  dictionary builder, merges that overlap large commits, and commit runs built
  without reading their source back.

## Measured (50k Turkish documents, same session, 28 November)

Siftwake, Tantivy and SQLite FTS5 in the same harness and session, prefix
matching, 500 documents per commit; every page checked against an independent
model.

| | Siftwake 0.2.0 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first page + 50 documents, sum of medians | **22.8 ms** | 32.9 ms | 63.8 ms |
| Exact count + 50 documents | **26.0 ms** | 36.9 ms | 97.9 ms |
| With 2–32 MiB documents in the results | **270.5 ms** | 782.0 ms | 943.9 ms |
| Ingest peak private commit | 18.0–20.6 MiB | 42.4–43.2 MiB | **17.8 MiB** |
| Ingest + maintenance | 20.4–21.5 s | **10.0–10.2 s** | 10.7–10.8 s |
| Retained disk | 270.5 MB | **128.4 MB** | 223.3 MB |
| Warm open to first result, p50 | 26.0 ms | 6.1 ms | **5.2 ms** |
| Single update until visible, p50 | 34.1 ms (**1.6 ms** with the light WAL) | 42.9 ms | 1.7 ms |

Word matching gives 19.1 ms against 27.8 and 34.2 ms for the same first pages.
Before SWWRD003 the 41 first pages took 59.1 ms against Tantivy's 33.2 ms
(morning session), and the dictionary was 39% larger. 0.1.5-preview had no
word or prefix matching, so it has no direct comparison.
[Three-engine report](THREE-ENGINE-50K-20261128.md) ·
[Performance](PERFORMANCE.md) · [Open work](OPEN-WORK.md)

## Breaking changes

- **Default matching is `Prefix`.** 0.1.5-preview matched substrings. Set
  `matching: Substring` (JSON `"matching":"substring"`) for the old behavior.
- **Search API.** The separate search functions are replaced by `search` and
  `search_cancellable`; `SearchPage` and `FirstPage` are `Page`. Ordering by
  `mtime` needs no registration: it is in the default `sorted_fields`.
- **Open API.** `open_strict`, `open_deferred`, `open_record_reads`,
  `open_sealed` and `OpeningDatabase` are removed; use `open_with_options`
  with `Options::check`. `Check::Deferred` and `record_reads` are removed.
- **Write API.** `commit_owned` and the in-memory delta are removed;
  `commit_streamed_chunks` is `commit_chunked`.
- **Settings.** Session setters moved into `Options` (`derived_indexes`,
  `revision_reclamation`, `streamed_wal_layer`) or to `siftwake::diag`.
- **Stats.** `resident_documents` and `resident_text_bytes` (always 0) are
  removed from `Stats` and from the JSON protocol's `stats` output.
- **Cargo features.** The experimental features, their old names and the
  component features are removed; the default build is the engine.

## Storage compatibility

Sources and the WAL keep FDBLOG04, and 0.1 fixtures open without rewriting
their bytes. New runs write SEG06 postings; SEG05 runs from earlier versions
still open and merge. Word dictionaries from earlier builds (SWWRD002) are
ignored and rebuilt by maintenance; until then those runs answer through
trigrams with the same results.

## Known limits

- Ingest is about 2× slower than the Tantivy and SQLite comparators at the
  same commit size; retained disk is 2.1× Tantivy's and 1.2× SQLite's.
- Open to first result takes ~26 ms warm against ~5–6 ms.
- The light WAL layer (fast single updates) stays opt-in: visibility during
  its threshold flush and concurrent search are unmeasured, and a 32 MiB
  commit while the layer holds a large document is slower (1.2 s against
  0.7 s).
- Not measured for 0.2.0: cold cache, concurrent writes during search, terms
  with punctuation on the trigram path.

[Validation record](VALIDATION-0.2.0.md) · [API map](API-MAP.md) ·
[Paths](PATHS.md) · [Version map](VERSIONING.md)
