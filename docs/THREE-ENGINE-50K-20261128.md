# Siftwake, Tantivy and SQLite FTS5, 50k (28 November 2026, evening)

Same session, same harness, same first 50,000 documents of the audited cap200k
Turkish corpus (SHA `881756DA…CF12`), original bodies, 500 documents per
commit. Two blocks; the arm order of the second block is reversed. Every page
of every engine was checked against an independent model that scans the corpus
word by word; no page differed. No retries were needed.

Logs, run script and analysis: [three-engine-20261128](benchmarks/three-engine-20261128/)
(`prefix/` and `word/`, `summary.json` in each).

## Results

Prefix matching (the Siftwake default). Ranges are the two blocks.

| Measurement | Siftwake 0.2.0 | Siftwake + light WAL | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first 50 results, sum of medians (p95) | **22.8 (29.0) ms** | 22.6 (28.7) ms | 32.9 (41.4) ms | 63.8 (71.5) ms |
| 41 queries, exact count + 50 results, sum of medians | **26.0 ms** | 25.3 ms | 36.9 ms | 97.9 ms |
| Fastest first page, of 41 queries | **32** | — | 8 | 1 |
| Same with 2–32 MiB documents in the results, first 50 | **270.5 ms** | 268.5 ms | 782.0 ms | 943.9 ms |
| Ingest + maintenance | 20.4–21.5 s | 20.3–20.5 s | **10.0–10.2 s** | 10.7–10.8 s |
| Write part (commits only) | 13.4–13.6 s | 13.4–13.7 s | 9.9–10.1 s | 10.0 s |
| Commit p50, 500 documents | 137–139 ms | 136–137 ms | 96–97 ms | **93 ms** |
| Retained disk after maintenance | 270.5 MB | 270.5 MB | **128.4 MB** | 223.3 MB |
| Ingest peak private commit | 18.0–20.6 MiB | 18.4–18.5 MiB | 42.4–43.2 MiB | **17.8 MiB** |
| Idle private commit | 2.3 MiB | 2.3 MiB | 1.0–1.1 MiB | **0.8 MiB** |
| Warm open, p50 | 23.9 ms | 24.0 ms | 3.8 ms | **1.5 ms** |
| Warm open to first result, p50 | 26.0 ms | 26.1 ms | 6.1 ms | **5.2 ms** |
| Single update until visible, p50 / p95 | 34.1 / 52.4 ms | **1.6 / 2.9 ms** | 42.9 / 72.2 ms | 1.7 / 9.6 ms |
| 32 MiB document: commit | **695–709 ms** | 1,192 ms | 818–826 ms | 1,101–1,110 ms |
| 32 MiB document: engine peak share | **37.7–38.1 MiB** | 97.0–97.4 MiB | 250.4 MiB | 141.4 MiB |
| Maintenance after the large documents | 3.0 s | 3.0 s | **4–5 ms** | 0.74 s |

Word matching (separate run, same session):

| Measurement | Siftwake 0.2.0 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first 50 results, sum of medians (p95) | **19.1 (24.9) ms** | 27.8 (36.2) ms | 34.2 (41.2) ms |
| 41 queries, exact count + 50 results, sum of medians | **20.3 ms** | 30.7 ms | 39.9 ms |
| Fastest first page, of 41 queries | **31** | 9 | 1 |
| With 2–32 MiB documents, first 50 | **263.2 ms** | 781.2 ms | 922.9 ms |
| Ingest + maintenance | 18.1–20.4 s | 9.1–10.1 s | 10.8–10.9 s |

- Where Siftwake is not the fastest first page, it trails by at most 0.17 ms
  per query (word) and 0.14 ms (prefix).
- Siftwake builds its substring (trigram) index as well as the word
  dictionary, so the same database also answers substring queries; the
  Tantivy and SQLite indexes of this run hold words only and cannot. The
  earlier substring baselines (SQLite FTS5 trigram: 47.8 s write, 421.7 MB)
  show what the trigram part costs those engines.
- Siftwake ingest is about 2× slower than both other engines; the retained
  disk is 2.1× Tantivy's and 1.2× SQLite's. SQLite matches Siftwake's ingest
  memory and has the lowest idle memory and the fastest open.
- SQLite's exact count is a second `count(*)` query; its first page is one
  query with a primary-key join for the documents.
- Siftwake's maintenance after the large documents includes the merge, the
  word dictionary and the order cache; Tantivy's had no merge left to do.
- The machine was steady in this session (Tantivy ingest 10.0–10.2 s, as in
  the steadier sessions of [Commit size](COMMIT-SIZE-50K-20261128.md)). The
  afternoon session of the same day (Siftwake 30.2–31.6 s, Tantivy 15.3–15.4 s,
  first pages 27.5 against 38.8 ms) was slower for both engines.

## Configurations

- **Siftwake:** 0.2.0 working tree on `ab59d4a` (the engine code of the
  release), default `Options`, `Check::Sealed` open, `maintain_idle` and
  derived caches built before the measurements. The light WAL arm sets
  `streamed_wal_layer` for every write after the seed.
- **Tantivy 0.27.0:** one writer thread, 32 MB arena, a word field
  (`SimpleTokenizer` + `LowerCaser`) over folded text, no positions or field
  norms, LZ4 doc store, index sorted by key, `set_max_expansions(u32::MAX)`
  for prefix queries.
- **SQLite FTS5** (bundled SQLite of `rusqlite` 0.40.2): WAL,
  `synchronous=FULL`, 2 MiB page cache, no mmap, file temp store, as in the
  earlier SQLite baselines. Documents in a `docs` table; a contentless FTS5
  table (`detail=none`, `columnsize=0`, no prefix index) holds the words of
  the folded title and text. The words are split in the harness by the same
  rule as the oracle (runs of `char::is_alphanumeric`) and joined by spaces;
  the `unicode61` tokenizer treats every category except separators as a
  token character, so FTS5 sees the same words. Prefix queries are
  `"term"*`, word queries `"term"`, terms joined by `AND`. Maintenance is
  FTS5 `optimize` and `wal_checkpoint(TRUNCATE)`. Updates use the FTS5
  `delete` command with the row's original words. The plan is a virtual
  table scan plus a primary-key lookup per hit (logged in `*-sqlite-matrix.jsonl`).
- Per arm and block: seed, full document verification (SQLite also
  `integrity_check` and FTS5 `integrity-check`), 6 warm opens, idle, 41-query
  matrix with 12 samples per query, three large documents (2, 8 and
  32 MiB − 64 KiB) each in its own process, maintenance, the matrix again with
  the large documents, 24 single-document updates.
- Memory is the OS process private commit of the harness process, which
  includes the harness's own state.

## Not measured

Cold cache, concurrent writes during search, terms with punctuation (the
Tantivy and SQLite arms accept only single-word terms), SQLite with a prefix
index, other commit sizes for SQLite.
