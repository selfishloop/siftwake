# Siftwake 0.4.1

A C# library, smaller files for short documents and faster searches for common
words. This is the current stable version. Releases before 1.0 may still change
the API and the format.

## Before you upgrade

- **Back up the database folder first: there is no way back.** This release opens
  databases of 0.4.0 as they are, but the first opening changes the folder so that
  0.4.0 refuses it ("database format is newer than this release"). Tried with the
  released 0.4.0 on 100,000 documents.
- **The files of the documents now end in `.swdb`** instead of `.fdb`. Old files
  keep their name and are read as before; merges replace them. If your backup or
  antivirus rules name `.fdb`, add `.swdb`.
- **Small commits always go to the log.** `Options::streamed_wal_layer` and, in the
  C ABI, `SW_OPEN_DIRECT_COMMITS` are gone. If you did not set them, nothing changes.
- **The C ABI is version 11** (0.4.0: 9). See [C ABI](#c-abi).

## C# library

`Siftwake` for .NET 8 or later on Windows x64, with the native library inside the
package. It opens an index, writes, searches, reads documents back and keeps the
index in shape on a thread of its own:

```csharp
using var index = SiftwakeIndex.Open("search-index");
index.Upsert(1, "Kitaplarımızdan biri kayboldu.", title: "Kayıp kitap");
foreach (var id in index.Search("kitap").Ids)
    Console.WriteLine(index.Get(id)?.Title);
```

[Guide](../bindings/dotnet/README.md). What the C# layer adds to the C ABI: 50,000
Wikipedia documents, a Windows 11 PC, warm cache, one thread, 41 queries, first 50
results, the fastest of 24 calls of each query, median over the queries:

| | C ABI | C# |
| --- | ---: | ---: |
| Start of a word, best first | 0.067 ms | 0.066 ms |
| Whole word, best first | 0.061 ms | 0.069 ms |
| Start of a word, newest first | 0.105 ms | 0.105 ms |
| Substring, newest first | 0.173 ms | 0.170 ms |
| Commit of 500 documents, median ᵃ | 57 ms | 62-65 ms |

ᵃ In C# with turning the strings into UTF-8. Reading one document of about 2,900
characters with `Get` takes 0.012-0.015 ms, and one `Upsert` of a single document
1.4 ms. [Raw data](benchmarks/dotnet-20261229/)

## Smaller files

Short documents are compressed with zstd and a shared dictionary, and each one
carries a smaller header.

| Disk after maintenance | 0.4.0 | 0.4.1 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 1 million passages of about 300 bytes ᵇ | 416 MB | **306 MB** | 270 MB | - |
| 100,000 generated documents of 1,000 bytes | 111 MB | **84 MB** | 106 MB | 203 MB |
| 1 million of them | 1,066 MB | **804 MB** | 1,035 MB | 1,979 MB |

ᵇ After `merge_all`. Tantivy takes 291 MB with the keys of the documents. The
substring index is included in Siftwake's sizes; the other two have none.
[Measurements](benchmarks/short-docs-20261228/README.md)

## Faster searches

1 million generated documents, Linux, four cores, warm, one reader, keys only,
before and after on the same databases:

| A word in half of the documents | Before | 0.4.1 |
| --- | ---: | ---: |
| First result | 0.47 ms | 0.025 ms |
| First 100 results | 0.55 ms | 0.10 ms |
| Exact count | 3.58 ms | 0.50 ms |

- A filter on a number no longer costs 0.3 ms more in some databases, a known limit
  of 0.4.0.
- Put a number field into `sorted_fields` and filters on it are read from its order
  cache: 0.13 instead of 0.50 ms for a word with 100 hits in 100,000 documents. It
  takes 12 bytes of disk for each document.

[Measurements](benchmarks/number-filter-20261228/summary.txt)

## C ABI

- Version 10: `sw_content_get` reads a document back.
- Version 11: `sw_content_search_with` limits a search to a range of `mtime` and
  `size`. Bit 1 of the open flags (`SW_OPEN_DIRECT_COMMITS`) is refused.

The DLL on Windows, 50,000 Wikipedia documents, warm, median of 41 queries: 0.134 ms,
0.131 with 0.4.0. The disk went from 131 to 122 MB.

## Fixed

- `recover` skipped a commit of the log without a word when its first byte was
  damaged. It now reports the loss.
- Files that a merge had replaced could stay on the disk when the database was closed
  right after it. No document was lost; closing now removes them.

## Good to know

- One process owns a database directory. The notes of
  [0.4.0](RELEASE-0.4.0.md#known-limits) apply, without the ones about direct commits
  and range filters.
- The C# library is for Windows x64.
- On Linux, glibc keeps freed memory for the next allocation. `MALLOC_ARENA_MAX=2` in
  the environment of the program, or jemalloc as its allocator, lowers the memory of a
  process that writes all day: 23 or 18 MB instead of 67 MB in a four-minute load.

## Checks

The standard suite of 29 December 2026, all PASS:

- Tests: Linux 556, Windows 564, no failures.
- Killed processes and full disks: no acknowledged write lost, every refused
  operation left a sound database.
- Forced resets of the virtual machine: 10 of 10 on Linux and on Windows (a reset does
  not empty the own cache of an SSD).
- Loads of 30 minutes on both systems, and of two hours on Linux: 7.5 million
  operations, no wrong answer, a sound full check at the end, longest commit 0.29 s.
- An upgrade from the released 0.4.0 with 100,000 documents.

[Raw results](benchmarks/suite/)

Earlier notes: [0.4.0](RELEASE-0.4.0.md).
