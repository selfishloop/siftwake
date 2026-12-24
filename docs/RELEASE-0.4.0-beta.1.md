# Siftwake 0.4.0-beta.1

Best matches first, small commits several times faster by default, and faster
searches for common words. This is a **pre-release**: 0.3.6 stays the current
stable version.

- A 0.3.6 database opens as it is; maintenance rebuilds the word dictionaries.
  Until it has, relevance reads the documents instead and is slower.
- The storage format may change once more, in beta 2. Keep the source of your data:
  a later beta may need it to be loaded again.
- **The C ABI is version 7** (see [C ABI](#c-abi)).

## Best matches first

`Sort::Relevance` ranks by BM25: rare terms, frequent use in a document, short
documents and titles count more, and a whole word counts more than a part of
one. Every term is still required, and the end of a word may be missing as
before. The counts are part of the word dictionary (SWWRD006), about 5% more
disk.

First 10 results with documents, title and text, Linux, warm cache, median.
Tantivy searches whole words only; Siftwake also finds words that start with
the term.

| | Siftwake | Tantivy 0.27.0 |
| --- | ---: | ---: |
| 1 million generated documents: `ve` | 0.67 ms | 5.40 ms |
| `ve bir` | 6.1 ms | 18.0 ms |
| `fatura rapor` | 5.4 ms | 8.3 ms |
| 50,000 Wikipedia documents: `ve bir` | 0.42 ms | 1.35 ms |
| `türkiye cumhuriyeti` | 0.64 ms | 0.36 ms |
| `bir futbolcu` | 0.73 ms | 0.39 ms |

## Small commits are light by default

A commit of at most 128 mutations and 8 MiB is one synced append to the log
and can be searched at once; its index files are written later in the
background. It is as durable as before. At the same write rate (100,000
documents, three readers):

| | Direct | Light (now default) |
| --- | ---: | ---: |
| Linux: commit p50 / p99 | 13.5 / 21.5 ms | 7.4 / 16.1 ms |
| Linux: search p50 / p99 | 1.43 / 5.3 ms | 1.69 / 4.8 ms |
| Windows: commit p50 / p99 | 47 / 79 ms | 20 / 34 ms |
| Windows: search p50 / p99 | 1.09 / 4.2 ms | 1.22 / 3.5 ms |

The median search beside a writer is 12 to 18% slower. `streamed_wal_layer:
false` in `Options` (C ABI: `SW_OPEN_DIRECT_COMMITS`) brings the old way back.

## Faster searches

- **Words that start with common terms**, first 50 in key order, warm, against
  the same code without the change: 1 million generated documents, `ve bir` 85
  → 20 ms, `istanbul fatura` 25 → 8.6 ms; 50,000 Wikipedia documents, `ve bir`
  7.5 → 3.0 ms, `bir futbolcu` 3.8 → 1.3 ms.
- **Newest first, a word with 1,000 results** at 1 million documents: 1.75 →
  0.97 ms.
- **Cold cache**, 1 million documents on a network disk: open 70 → 18 ms, open
  and first relevance search `ve` 161 → 73 ms. Tantivy is still ahead (32 ms).

[Measurements](benchmarks/search-speed-20261224/summary.txt)

## C ABI

- `SW_ORDER_RELEVANCE` for searches.
- `sw_content_open_with` with two flags: `SW_OPEN_DIRECT_COMMITS`, and
  `SW_OPEN_STORE_TITLES`, which stores titles and searches them.
- Hosts that call `sw_content_open` get light commits without a change.

## Checks

The standard suite of 24 December 2026, in both commit modes, all PASS:

- Tests: Linux 486, Windows 497, no failures.
- Killed processes: 104 rounds in each mode on Linux; no acknowledged write lost.
- Forced machine resets: 40 of 40 on Linux, 10 of 10 on Windows.
- Full disk: 135 rounds in each mode; every refused operation left a sound
  database.
- Answers compared with a reference, up to the large set: no wrong answer.
- 30 minutes of writes and searches at once: no wrong answer. Linux, light:
  commit p50 / p99 7.7 / 27.5 ms (longest 76), search 1.7 / 7.6 ms, resident
  memory at most 91 MB. Linux, direct: commit 11.4 / 27.8 ms (longest 98).
  Windows, light: commit 11.8 / 49 ms (longest 248).
- 0.3.6 databases: 20, half of them from a killed writer, opened in both modes
  without losing an acknowledged write.

The suite ran on the release code before its version number was set.
[Raw results](benchmarks/suite/)

**Not run:** loads of 2 and 8 hours, 5 and 10 million documents, light commits
with a cold cache or at 1 million documents. **A forced reset does not test a
physical SSD losing its own cache.**

## Known limits

- On Windows a commit can still take more than 150 ms. One of 2.8 s was seen
  in one of three 30-minute runs with direct commits; its cause is not known.
- Two or more common words that Tantivy searches in the text alone are 4 to 10
  times faster there.
- Relevance for terms of one or two letters without a whole word of their own
  takes 10 ms at 50,000 documents (`ol ka`) and up to 80 ms at 1 million.
- Relevance with `Match::Substring` takes 28 to 70 ms at 50,000 documents when a
  term is one or two letters (`ve`, `ka`); 0.3 to 5 ms for longer terms.
