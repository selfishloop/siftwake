# Siftwake for .NET

Full-text search inside your program, on your disk. No server, nothing to
install: the package contains the native library for Windows x64.

```
dotnet add package Siftwake
```

From the [release page](https://github.com/selfishloop/siftwake/releases): put the
`.nupkg` into a folder and run `dotnet nuget add source <folder>` first.

```csharp
using Siftwake;

using var index = SiftwakeIndex.Open("search-index");

index.Upsert(1, "Kitaplarımızdan biri kayboldu.", title: "Kayıp kitap");
index.Upsert([
    new Document(2, "Yeni kitap raflarda.", "Duyuru"),
    new Document(3, "Toplantı yarın saat üçte.", "Ajanda"),
]);

SearchResult result = index.Search("kitap");
foreach (var id in result.Ids)
    Console.WriteLine($"{id}: {index.Get(id)?.Title}");
```

A search returns the IDs you gave, best match first. `Get` reads a document back
as it was written, or null when it was removed meanwhile.

| | |
| --- | --- |
| Match | `Prefix` (default, start of a word), `Word`, `Substring` |
| Order | `Relevance` (default, BM25), `NewestFirst`, `OldestFirst`, `Id` |
| Filter | `MinModified`, `MaxModified`, `MinSize`, `MaxSize` |
| Write | `Upsert`, `Remove`; one call is one step, on the disk when it returns |
| Upkeep | done by a background thread; `Maintain()` waits for it, `MergeAll()` makes searches faster after a large load |
| Read | `Get` for the whole document, `GetInfo` for its numbers only, `GetIds` |
| Safety | `Backup`, `StartCheck`, `Recover`, the `Warning` event |

Options go after the query, for example files changed in the last week:

```csharp
var week = DateTimeOffset.UtcNow.AddDays(-7).ToUnixTimeMilliseconds();
index.Search("kitap", new() { MinModified = week, Order = Order.NewestFirst });
```

- Write many documents with one `Upsert(IEnumerable<Document>)`, 1,000 to 10,000
  at a time. One call per document is much slower.
- Open a folder once and keep the instance. It may be used from any thread, and
  one process has the folder at a time.
- Dispose it at the end. An index that is never disposed stays open until the
  process ends; no finished write is lost.
- `Modified` can be any number that grows with time, for example
  `DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()`.
- Errors are a `SiftwakeException` with a `Status`. A full disk is `IoError`:
  that write was not made and the index goes on.

Needs .NET 8 or later, 64-bit, on Windows. Before version 1.0 the interface and
the files may still change: keep a way to build the index again.

## Build it yourself

`./pack.ps1` builds the native library (Rust 1.89 or later) and the package in
`out/`. `dotnet test Siftwake.Tests` runs the tests after that.
