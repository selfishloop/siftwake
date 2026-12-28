# Performance evidence

Results describe the named corpus, implementation, settings, physical layout
and session. The reports preserve failed runs and known limitations.

## Siftwake 0.4.0, Tantivy and SQLite FTS5, 50k (27 December 2026)

Same machine type, harness, corpus and method as the 25 December section below.
Compare engines within one session only. Relevance ranking was measured
separately ([README](../README.md#best-matches-first)).

| Measurement | Siftwake, default (light WAL) | Siftwake, direct commits | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 20.6 (22.1) ms | 19.2 (22.0) ms | 45.3 (55.8) ms | 72.7 (81.2) ms |
| 41 queries, exact count, sum of medians | 21.1 ms | 20.5 ms | 49.2 ms | 107.7 ms |
| Word matching, first page / exact | 16.9 / 17.3 ms | 17.0 / 17.4 ms | 36.9 / 41.2 ms | 42.2 / 48.3 ms |
| With large documents, first page | 454.5 ms | 456.0 ms | 1,492.0 ms | 1,437.6 ms |
| Ingest + maintenance | 11.8–12.5 s | 12.1–12.6 s | 19.9–20.4 s | 20.2–20.5 s |
| Commit of 500 documents, p50 | 106–109 ms | 106–110 ms | 189–199 ms | 180–183 ms |
| Retained disk | 130.1–132.5 MB | 130.1–132.7 MB | 128.4 MB | 223.3 MB |
| Ingest peak private commit | 27.5–31.2 MiB | 25.7–27.6 MiB | 41.6–44.1 MiB | 17.7–17.8 MiB |
| Idle private commit | 1.1–1.3 MiB | 1.1–1.2 MiB | 1.0 MiB | 0.7 MiB |
| After the 41-query run | 45.5–48.1 MiB | 45.4–48.1 MiB | 51.6–53.8 MiB | 46.8–49.3 MiB |
| Open to first result, p50 | 5.6–6.2 ms | 5.3–6.2 ms | 5.8 ms | 4.0–5.5 ms |
| Single update until visible, p50 | 5.6–5.7 ms | 48–55 ms | 101–102 ms | 5.3–5.5 ms |
| 8 MiB document: engine peak share | 13.9–14.6 MiB | 10.7–10.9 MiB | 77–78 MiB | 45–46 MiB |
| 32 MiB document: engine peak share | 17.9–18.5 MiB | 18.0–18.9 MiB | 250 MiB | 141–142 MiB |
| 32 MiB document: commit | 1.03–1.05 s | 0.76–0.83 s | 1.35–1.39 s | 1.52–1.57 s |
| Maintenance after large documents | 515–538 ms | 507–512 ms | 3.8–4.9 ms | 1,115–1,144 ms |

- Siftwake's first page was the fastest in 41 of 41 prefix queries and in 40 of 41
  word queries; the other is a tie with Tantivy.
- Not measured: cold cache, relevance, substring matching against the other
  engines, and searching while writing.

[Report](THREE-ENGINE-50K-20261227.md)

## Siftwake 0.4.0-beta.2, Tantivy and SQLite FTS5, 50k (25 December 2026)

Same machine type, harness, corpus and method as the 23 December section below.
Compare engines within one session only.

| Measurement (prefix matching) | Siftwake, default (light WAL) | Siftwake, direct commits | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 20.7 (23.4) ms | 20.1 (22.1) ms | 47.8 (56.5) ms | 68.2 (80.6) ms |
| 41 queries, exact count, sum of medians | 22.1 ms | 21.8 ms | 50.1 ms | 104.0 ms |
| Word matching, first page / exact | — | 16.5 / 17.8 ms | 39.9 / 43.0 ms | 39.4 / 44.7 ms |
| With large documents, first page | 443.7 ms | 431.5 ms | 1,421.8 ms | 1,297.7 ms |
| Ingest + maintenance | 12.2–12.3 s | 12.0–12.4 s | 19.6 s | 19.4–19.7 s |
| Commit of 500 documents, p50 | 105–108 ms | 105 ms | 187–191 ms | 171 ms |
| Retained disk | 132.7–134.1 MB | 131.1–132.5 MB | 128.4 MB | 223.3 MB |
| Ingest peak private commit | 26.6–29.7 MiB | 27.9–28.9 MiB | 43.0–43.8 MiB | 17.7–17.8 MiB |
| Idle private commit | 1.2–1.3 MiB | 1.2 MiB | 1.0 MiB | 0.7 MiB |
| Open to first result, p50 / p95 | 6.4 / 8.2 ms | 6.3 / 6.8 ms | 5.7 / 7.1 ms | 5.3 / 7.1 ms |
| Single update until visible, p50 / p95 | 5.8 / 7.9 ms | 57.9 / 88.9 ms | 107.3 / 214.5 ms | 5.4 / 11.9 ms |
| 32 MiB document: engine peak share | 18.2–18.3 MiB | 19.2 MiB | 249.8–250.5 MiB | 141.3–142.0 MiB |
| Maintenance after large documents | 755–767 ms | 749–758 ms | 3.7–3.8 ms | 1,089–1,098 ms |
| Maintenance after large documents: peak private | 9.6 MiB | 9.6–9.9 MiB | 3.4–3.5 MiB | 3.4 MiB |

- Siftwake's first page was the fastest, or level with it, in 41 of 41 prefix
  and 41 of 41 word queries.
- Not measured: cold cache, substring matching against the other engines, and
  searching while writing.

[Report](THREE-ENGINE-50K-20261225.md)

## Siftwake 0.3.6, Tantivy and SQLite FTS5, 50k (23 December 2026)

Same harness, corpus and method as the 18 December section below, on another
machine: Azure, Windows Server 2022, Xeon Platinum 8573C, 4 logical
processors, 16 GB. It is slower than the earlier one, so compare engines
within one session only.

| Measurement (prefix matching) | Siftwake 0.3.6 | Siftwake + light WAL | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 23.5 (26.6) ms | 23.7 (27.0) ms | 47.2 (57.9) ms | 78.7 (97.1) ms |
| 41 queries, exact count, sum of medians | 27.9 ms | 28.2 ms | 51.6 ms | 117.1 ms |
| Word matching, first page / exact | 18.5 / 20.5 ms | — | 39.2 / 42.4 ms | 39.9 / 46.6 ms |
| With large documents, first page | 461.2 ms | 464.8 ms | 1,549.4 ms | 1,366.5 ms |
| Ingest + maintenance | 15.3–15.8 s | 15.2–15.5 s | 19.3–20.2 s | 20.3–20.9 s |
| Commit of 500 documents, p50 | 107–110 ms | 105–122 ms | 182–192 ms | 175–176 ms |
| Retained disk | 134.0 MB | 133.5–134.0 MB | 128.4 MB | 223.3 MB |
| Ingest peak private commit | 24.1–24.3 MiB | 23.4–25.0 MiB | 41.3–42.3 MiB | 17.7 MiB |
| Idle private commit | 1.0 MiB | 1.0–1.1 MiB | 1.0 MiB | 0.7 MiB |
| Reader ready to first result, p50 / p95 | 5.5 / 6.5 ms | 5.7 / 7.1 ms | 5.8 / 6.1 ms | 5.7 / 7.4 ms |
| Single update until visible, p50 / p95 | 59.9 / 101.7 ms | 6.4 / 10.2 ms | 112.8 / 237.7 ms | 5.2 / 14.0 ms |
| 32 MiB document: engine peak share | 18.2–18.6 MiB | 64.1–65.1 MiB | 250.0–250.5 MiB | 141.4 MiB |
| Maintenance after large documents | 978–979 ms | 1,001–1,004 ms | 3.9–4.0 ms | 1,155–1,205 ms |
| Maintenance after large documents: peak private | 6.0 MiB | 5.6 MiB | 3.4–3.5 MiB | 3.4 MiB |

- Siftwake had the fastest first page in 41 of 41 prefix and 41 of 41 word
  queries.
- Not measured: cold cache, substring matching against the other engines, and
  searching while writing.

[Report](THREE-ENGINE-50K-20261223.md)

## Siftwake 0.3.3, Tantivy and SQLite FTS5, 50k (18 December 2026)

Same harness, corpus, method and script as the 15 December section below.
All three engines ran 1.3–1.5× faster than in that session, so compare
engines within one session only.

| Measurement (prefix matching) | Siftwake 0.3.3 | Siftwake + light WAL | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 19.5 (23.4) ms | 19.1 (22.2) ms | 36.4 (49.1) ms | 63.8 (72.9) ms |
| 41 queries, exact count, sum of medians | 23.0 ms | 22.6 ms | 41.4 ms | 97.6 ms |
| Word matching, first page / exact | 15.2 / 16.7 ms | — | 28.7 / 32.6 ms | 33.4 / 39.7 ms |
| With large documents, first page | 213.8 ms | 209.3 ms | 815.8 ms | 960.0 ms |
| Ingest + maintenance | 8.1–12.1 s | 8.2–8.3 s | 8.5–9.1 s | 10.4–10.5 s |
| Retained disk | 134.0 MB | 134.0 MB | 127.6–128.4 MB | 223.3 MB |
| Ingest peak private commit | 25.5–27.8 MiB | 26.0–27.8 MiB | 43.6–47.5 MiB | 17.9 MiB |
| Idle private commit | 1.3–1.4 MiB | 1.3–1.4 MiB | 1.1 MiB | 0.8 MiB |
| Reader ready to first result, p50 | 5.4–5.8 ms | 5.4 ms | 7.5–7.6 ms | 3.2–4.9 ms |
| Single update until visible, p50 / p95 | 17.4–18.7 / 25.7–27.1 ms | 1.5 / 3.2 ms | 34.4–35.9 / 55.2–56.5 ms | 1.6–2.0 / 5.4–8.0 ms |
| 32 MiB document: engine peak share | 17.7–18.9 MiB | 64.8–64.9 MiB | 250.0–250.3 MiB | 141.0–141.6 MiB |
| Maintenance after large documents | 762–793 ms | 758–764 ms | 5.0–5.5 ms | 680–687 ms |
| Maintenance after large documents: peak private | 6.0–6.2 MiB | 5.8–5.9 MiB | 3.5 MiB | 3.5 MiB |

- Siftwake had the fastest first page in 41 of 41 prefix and 41 of 41 word
  queries.
- Ingest + maintenance: 12.1 s in the first run of the session, 8.1–8.5 s in
  the other three.
- Ingest peak is above the 22.0–25.2 MiB of 0.3.2: merges now collect the gram
  lists while they copy.
- Searching while writing was measured for Siftwake only
  ([report](CONCURRENT-LOAD-50K-20261217.md)).
- Not measured: cold cache, Linux, more than 50k documents, substring
  matching against the other engines in this session.

[Report](THREE-ENGINE-50K-20261218.md)

## Siftwake 0.3.2, Tantivy and SQLite FTS5, 50k (15 December 2026)

Same harness, corpus and method as the 3 December section below
([script](benchmarks/three-engine-20261215/run.ps1), unchanged). Binaries
built from `c7862bd`; the Tantivy arm again without `lz4_flex` safe-decode.
All engines ran 1.1–1.5× slower than on 3 December, so compare within this
session.

| Measurement (prefix matching) | Siftwake 0.3.2 | Siftwake + light WAL | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 28.3 (43.0) ms | 26.7 (39.3) ms | 52.4 (71.8) ms | 86.9 (117.5) ms |
| 41 queries, exact count, sum of medians | 33.9 ms | 31.5 ms | 57.2 ms | 131.2 ms |
| Word matching, first page / exact | 20.8 / 22.8 ms | — | 42.1 / 47.6 ms | 40.7 / 46.8 ms |
| With large documents, first page | 306.1 ms | 268.3 ms | 1,080.7 ms | 1,237.5 ms |
| Ingest + maintenance | 12.0–13.6 s | 12.1–12.4 s | 12.8–13.4 s | 10.8–15.7 s |
| Retained disk | 134.0 MB | 134.0 MB | 127.6–128.4 MB | 223.3 MB |
| Ingest peak private commit | 22.0–25.2 MiB | 22.6–23.9 MiB | 45.8–48.1 MiB | 17.8–17.9 MiB |
| Idle private commit | 1.2–1.4 MiB | 1.3 MiB | 1.0 MiB | 0.8 MiB |
| Reader ready to first result, p50 | 7.8–8.6 ms | 8.7 ms | 12.1 ms | 4.0–7.5 ms |
| Single update until visible, p50 / p95 | 27.7–30.4 / 41.9–49.6 ms | 2.4 / 4.7 ms | 43.3–47.4 / 64.5–77.7 ms | 2.2–2.7 / 8.1–8.2 ms |
| 32 MiB document: engine peak share | 17.7–18.6 MiB | 64.6–64.8 MiB | 250.0–250.2 MiB | 140.9–141.4 MiB |
| Maintenance after large documents | 1,356–1,465 ms | 1,360–1,395 ms | 7.8–8.1 ms | 681–1,037 ms |
| Maintenance after large documents: peak private | 5.1–5.3 MiB | 5.3 MiB | 3.5 MiB | 3.4–3.5 MiB |

- Siftwake had the fastest first page in 41 of 41 prefix and 41 of 41 word
  queries.
- The light WAL arm still takes 65 MiB for a 32 MiB commit: the large-document
  path in pieces does not cover the WAL layer yet.
- Not measured: cold cache, concurrent load, Linux, more than 50k documents,
  substring matching against the other engines in this session.

[Report](THREE-ENGINE-50K-20261215.md)

## Siftwake 0.3.0, Tantivy and SQLite FTS5, 50k (3 December 2026)

Same harness and method as the 0.2.0 section below: first 50,000 documents
of the audited cap200k Turkish corpus (SHA `881756DA…CF12`), 500 documents per
commit, two blocks with reversed arm order, 12 warm samples per query and
block, every page checked against the independent model. Tantivy runs from a
build with its own `lz4_flex` setting (no safe-decode); the Siftwake and
SQLite arms use the safe settings.

| Measurement (prefix matching) | Siftwake 0.3.0 | Siftwake + light WAL | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 19.6 (22.7) ms | 20.5 (25.7) ms | 33.4 (43.5) ms | 65.8 (77.1) ms |
| 41 queries, exact count, sum of medians | 23.1 ms | 24.2 ms | 37.8 ms | 100.0 ms |
| Word matching, first page / exact | 16.6 / 18.2 ms | — | 30.0 / 33.5 ms | 35.2 / 41.0 ms |
| With large documents, first page | 257.2 ms | 253.8 ms | 967.1 ms | 1,182.0 ms |
| Ingest + maintenance | 10.3–11.8 s | 11.8–12.0 s | 11.9–13.0 s | 14.0–14.4 s |
| Retained disk | 169.6 MB | 169.6 MB | 127.6–128.4 MB | 223.3 MB |
| Ingest peak private commit | 23.2–24.1 MiB | 23.6–24.2 MiB | 44.9–46.8 MiB | 17.8 MiB |
| Idle private commit | 1.2 MiB | 1.1 MiB | 1.0–1.1 MiB | 0.8 MiB |
| Reader ready to first result, p50 | 5.4 ms | 5.9 ms | 6.4 ms | 5.5 ms |
| Single update until visible, p50 / p95 | 26.6 / 44.2 ms | 2.4 / 4.3 ms | 44.7 / 71.5 ms | 2.3 / 6.5 ms |
| 32 MiB document: commit / engine peak share | 494–587 ms / 65 MiB | 1,062–1,118 ms / 97 MiB | 882–892 ms / 250 MiB | 1,147–1,215 ms / 141 MiB |
| Maintenance after large documents | 983–1,015 ms | 1,049–1,065 ms | 4.4–4.7 ms | 745–777 ms |

- 32 MiB row: measured before the large-document memory fix. With the fix
  the engine's share is 33 MiB (65 before, 38 in 0.2.0), same session, paired
  binaries ([report](LARGE-PEAK-50K-20261203.md)). On `main` after 0.3.1
  it is 18.3–18.5 MiB, and 18.7–18.8 MiB through the C ABI (65 before)
  ([report](BORROWED-COMMIT-50K-20261213.md)).
- Siftwake had the fastest first page in 40 of 41 prefix and 40 of 41 word
  queries; where it trails, by at most 0.02 ms.
- Not measured: cold cache, concurrent load, Linux (mapped reads are
  Windows-only), more than 50k documents, substring matching against the other
  engines.

[Report](THREE-ENGINE-50K-20261203.md) ·
[Logs](benchmarks/three-engine-20261203/) ·
[Mapped reads](MMAP-READS-50K-20261202.md) ·
[Disk breakdown](DISK-BREAKDOWN-50K-20261202.md)

## Siftwake 0.2.0, Tantivy and SQLite FTS5, 50k (28 November 2026)

Same session and harness for all three engines, same first 50,000 documents
of the audited cap200k Turkish corpus (SHA `881756DA…CF12`), 500 documents per
commit, two blocks with reversed arm order, 12 warm samples per query and
block. Every page of every engine was checked against an independent model
that scans the corpus word by word.

| Measurement (prefix matching) | Siftwake 0.2.0 | Siftwake + light WAL | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 22.8 (29.0) ms | 22.6 (28.7) ms | 32.9 (41.4) ms | 63.8 (71.5) ms |
| 41 queries, exact count, sum of medians | 26.0 ms | 25.3 ms | 36.9 ms | 97.9 ms |
| Word matching, first page / exact | 19.1 / 20.3 ms | — | 27.8 / 30.7 ms | 34.2 / 39.9 ms |
| With large documents, first page | 270.5 ms | 268.5 ms | 782.0 ms | 943.9 ms |
| Ingest + maintenance | 20.4–21.5 s | 20.3–20.5 s | 10.0–10.2 s | 10.7–10.8 s |
| Retained disk | 270.5 MB | 270.5 MB | 128.4 MB | 223.3 MB |
| Ingest peak private commit | 18.0–20.6 MiB | 18.4–18.5 MiB | 42.4–43.2 MiB | 17.8 MiB |
| Idle private commit | 2.3 MiB | 2.3 MiB | 1.0–1.1 MiB | 0.8 MiB |
| Reader ready to first result, p50 | 26.0 ms | 26.1 ms | 6.1 ms | 5.2 ms |
| Single update until visible, p50 / p95 | 34.1 / 52.4 ms | 1.6 / 2.9 ms | 42.9 / 72.2 ms | 1.7 / 9.6 ms |
| 32 MiB document: commit / engine peak share | 695–709 ms / 38 MiB | 1,192 ms / 97 MiB | 818–826 ms / 250 MiB | 1,101–1,110 ms / 141 MiB |

- Siftwake had the fastest first page in 32 of 41 prefix and 31 of 41 word
  queries; where it trails, the gap is at most 0.17 ms per query.
- Siftwake also keeps its substring (trigram) index; the Tantivy and SQLite
  indexes of this run hold words only and cannot answer substring queries.
- Tantivy: one writer thread, 32 MB arena, a word field (`SimpleTokenizer` +
  `LowerCaser`), no positions or field norms, LZ4 doc store,
  `set_max_expansions(u32::MAX)` for prefix queries.
- SQLite: WAL, `synchronous=FULL`, 2 MiB cache, a documents table and a
  contentless FTS5 table (`detail=none`, no prefix index) over the same words
  as the oracle; `optimize` and a truncating checkpoint after ingest.
- Not measured: cold cache for 0.2.0, concurrent writes during search, terms
  with punctuation, SQLite with a prefix index.

[Report](THREE-ENGINE-50K-20261128.md) ·
[Logs](benchmarks/three-engine-20261128/) ·
[Ingest stages](INGEST-STAGES-50K-20261128.md) ·
[Commit size](COMMIT-SIZE-50K-20261128.md)

## Earlier results

The first section below is an earlier session of the same 0.2.0 engine; the
sections after it describe earlier implementations and the substring matching
default of 0.1.5-preview.

### Siftwake 0.2.0 and Tantivy, afternoon session (28 November)

A slower session of the same day, before the three-engine run above.

Same session, same first 50,000 documents of the audited cap200k Turkish corpus
(SHA `881756DA…CF12`), 500 documents per commit, two blocks with alternating
arm order, 12 warm samples per query and block. Every page was checked against
an independent model that scans the corpus word by word.

| Measurement | Siftwake 0.2.0 | Siftwake + light WAL | Tantivy 0.27.0 |
| --- | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 27.5 (38.6) ms | 27.9 (37.8) ms | 38.8 (49.2) ms |
| 41 queries, exact count, sum of medians | 30.2 ms | 30.4 ms | 42.5 ms |
| Word matching, first page / exact | 24.7 / 25.2 ms | — | 34.6 / 37.3 ms |
| With large documents, first page | 460 ms | 406 ms | 1,109 ms |
| Ingest + maintenance | 30.2–31.6 s | 29.5–30.6 s | 15.3–15.4 s |
| Retained disk | 270.5 MB | 270.5 MB | 128.4 MB |
| Ingest peak private commit | 19.6 MiB | 19.3–20.3 MiB | 42.9 MiB |
| Reader ready, p50 / p95 | 26.2 / 30.3 ms | 27.2 / 38.0 ms | 4.3 / 5.1 ms |
| Single update until visible, p50 / p95 | 49.1 / 76.4 ms | 2.2 / 3.9 ms | 59.7 / 95.0 ms |
| 32 MiB document: commit / engine peak share | 763–879 ms / 37.6 MiB | 1,327–1,423 ms / 97 MiB | 1,076–1,199 ms / 250 MiB |

- Siftwake was faster in 30 of 41 first-page and 30 of 41 exact cases
  (prefix matching); the remaining Tantivy leads are at most 0.6 ms per case.
- The machine was slower in this session: the same Tantivy ingest took 10.8 s
  that morning. In a steadier session with the same settings Siftwake took
  20.5 s and Tantivy 9.2–10.1 s; with 1,000 documents per commit Siftwake took
  13.5–15.7 s and Tantivy 7.8–8.0 s. [Commit size](COMMIT-SIZE-50K-20261128.md)
- Tantivy settings: one writer thread, 32 MB arena, a word field
  (`SimpleTokenizer` + `LowerCaser`), no positions or field norms, LZ4 doc
  store, `set_max_expansions(u32::MAX)` for prefix queries.
- Not measured in this session: SQLite (measured in the three-engine session
  above), cold cache, concurrent writes during search.

[Report](WORD-DICTIONARY-50K-20261128.md) ·
[Logs](benchmarks/word-dictionary-20261128/large-comparison/) ·
[Ingest stages](INGEST-STAGES-50K-20261128.md)

### Siftwake, SQLite and Tantivy, 50k (16 November)

The 0.1.5-preview README summary used the paired 16 November Siftwake/Tantivy measurements
and the 29 October SQLite baseline on the same cap200k 50k prefix.
The SQLite column comes from a separate session with its recorded settings.
The complete 41-case first-page table is included in the README.
[SQLite baseline](TRWIKI-CAP200K-SCALE-20261029.md)

On 16 November 2026, Siftwake and Tantivy 0.27.0 processed
the same first 50,000 documents of the audited cap200k Turkish corpus.
Successful arm order was Siftwake → Tantivy → Tantivy → Siftwake. Each query path has
24 warm samples across two blocks.

| Measurement | Siftwake | Tantivy comparator |
| --- | ---: | ---: |
| First-page cases with lower p95 | 39 / 41 | 2 / 41 |
| Exact cases with lower p95 | 40 / 41 | 1 / 41 |
| Ingest and maintenance, two successful runs | 39.61–46.43 s | 16.44–16.79 s |
| Post-maintenance retained disk | 300.84 MB | 137.82 MB |
| Ingest peak private commit | 17.85–17.86 MiB | 37.42–38.40 MiB |
| Idle private commit | 2.37–2.38 MiB | 1.10–1.11 MiB |
| Warm open to first result p95 | 217.93 ms | 12.43 ms |
| Single update to visible result p95 | 143.23 ms | 81.17 ms |

Siftwake used strict open. Tantivy's full checksum verification ran in a separate
oracle phase. Its stored documents use LZ4, and the comparator builds a text
candidate index. Siftwake also indexes metadata and links. Its small streamed
WAL option was disabled, as in its current default configuration.

Tantivy had four interrupted seed attempts and one interrupted update series
in the session. Two seed attempts completed. Successful timings exclude failed
attempts and manual restart intervals. Windows access failures and unknown
worker causes are recorded in the full report.

Both successful blocks passed full document and 41-case search validation.
Open has 12 samples per arm, so nearest-rank p95 equals maximum.
These process memory values include the specified harness state.

[Full report](TANTIVY-COMPARISON-50K-20261116.md) ·
[All query timings](benchmarks/tantivy-comparison-50k-20261116/query-matrix.md) ·
[Raw samples](benchmarks/tantivy-comparison-50k-20261116/summary.json)

### Cold open against SQLite

The recorded 15 November run used the existing 50k churn layout with 39 Siftwake
runs. Four ETW-supported cold trials produced Siftwake open-to-first-result
885–909 ms and SQLite 6,663–6,696 ms. Corresponding warm results were
627–640 ms and 297–339 ms.

This is a different layout and protocol from the clean Tantivy experiment.
Each arm has two cold samples. Collector-specific lost-event counts were
unavailable. The combined ETL lost-event count was zero, and target file
reads were reconciled.
[Cold report and evidence](COLD-OPEN-PAIRED-50K-20261115.md)

## Memory and remaining work

The separate 50k motor-only run reported default ingest peak private commit
15.49–16.36 MiB and clean idle 2.20–2.26 MiB. Reclamation planning overlapped
the workload. Full revision rewrite peak was not established.
[Motor-only memory evidence](RECLAIM-MOTOR-ONLY-RAM-50K-20261114.md)

Current work targets single-update latency, ingest cost, disk footprint,
startup and idle allocations. Concurrent reads, commit tails, continuous
churn and snapshot-retained disk have their own recorded limits.
[Prioritized tasks](OPEN-WORK.md)
