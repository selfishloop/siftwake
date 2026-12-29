# Rust API

The Cargo package and crate are `siftwake`. Examples use the local dependency
from [Getting started](GETTING-STARTED.md). Public types are exported from
[lib.rs](../src/lib.rs).

## Opening

```rust
use siftwake::{Check, Database, Options};

let db = Database::open("data/db")?;               // default options
let db = Database::open_with_options("data/db", Options {
    check: Check::Strict,                          // verify everything first
    ..Options::default()
})?;
```

`Options::check` chooses how much `open` verifies:

| `Check` | Checks at open | Checks on read |
| --- | --- | --- |
| `Sealed` (default) | source length and manifest identity, index header/footer, seal | index blocks, term pages, document checksum and identity |
| `Strict` | full source CRC/native check, full index CRC, directory and record metadata | document checksum and identity |

`Sealed` uses a per-run seal written by an earlier verified open. A missing,
stale or damaged seal makes that run open strictly and writes a new seal.
With `Sealed`, damage in an area that is never read is not reported, and a
damaged source is reported by the read that reaches it. It does not reclaim
old generations; the next publication or a `Strict` open does. Use `Strict`
when the whole database must be verified before use; the CLI takes
`--strict` before the request argument.

Other open-time settings:

| `Options` field | Default | Meaning |
| --- | --- | --- |
| `sorted_fields` | `["mtime"]` | Fields `Sort::Field` may use; see [Sorted fields](#sorted-fields) |
| `derived_indexes` | `true` | Maintenance builds word dictionaries and order caches for new runs |
| `revision_reclamation` | `true` | Automatic stale-revision reclamation |
| `large_merges` | `true` | Maintenance merges every eight full runs into one large run |
| `max_delta_keys`, `max_delta_bytes` | 10,000, 16 MiB | Bounds of the light WAL layer; reaching one makes a commit flush it first |

## Documents and keys

A `Document` contains `key`, `title`, extracted UTF-8 `text`, JSON `fields`
and same-scope `links`. A `StoredDocument` adds `version`.

`Key` contains `scope`, `collection` and `id`. Each component is 1–1024 UTF-8
bytes, with control characters rejected. The key is unique within this tuple.
Scope is supplied by the host, which also handles authentication and access.

## Updates and atomic batches

`commit` takes a `Vec<Mutation>` or any iterator of `Mutation` or
`Result<Mutation>`; an `Err` item aborts the commit before anything is
written. A `Put` replaces the complete document at its key. A `Delete`
removes its visible value. All mutations in one successful batch share the
returned sequence. Each new stored document receives that sequence as its
version.

| Guard | Condition |
| --- | --- |
| `Any` | Apply to the current state |
| `Missing` | The key has no visible document |
| `Version { version }` | The visible document has this version |

The engine checks batch guards against the previous state. A guard conflict
rejects the batch. Duplicate mutations for the same key in one atomic batch
are rejected.

```rust
use siftwake::{Database, Document, Guard, Mutation};

fn replace(db: &mut Database, document: Document, version: u64) -> siftwake::Result<u64> {
    db.commit([Mutation::Put {
        document,
        guard: Guard::Version { version },
    }])
}
```

For a changed ID, submit `Delete { key: old_key, guard: old_guard }` and
`Put { document: new_document, guard: new_guard }` in the same batch.

A commit streams into the WAL: 1–10,000 mutations, subject to document,
frame and memory admission limits. **Each encoded document is at most
32 MiB** (`MAX_DOCUMENT_BYTES`, about 15,000 pages of Turkish text); a larger
one is `Invalid` with its key and size in the message, and nothing of the
commit is written. The WAL frame limit is 64 MiB per commit, so at most two
near-limit documents fit in one. Key strings are limited to 1 MiB per commit
and the estimated index-builder memory to 24 MiB; either can reject a batch before the frame limit. These constraints should be handled as input
errors. See [Limits](ENGINE.md#limits).

`commit_borrowed` is `commit` for documents whose title and text the caller
already holds: it takes `Result<MutationRef<'_>>` items, and a
`DocumentRef` borrows `title` and `text` as `&str`. The engine writes them to
its staging file straight from those buffers, so a large document is not
copied first. Guards, limits and the returned sequence are the same as for
`commit`.

`commit_chunked` is an explicitly non-atomic helper. It targets at most 32
mutations and 512 KiB of encoded entries per chunk. Each entry still passes
the entry limit. The success report includes acknowledged sequences and chunk
sizes. On a later error, earlier chunks remain committed and the error
contains their report.

## Search

`Query` selects a required scope, optional collection, text, exact metadata,
inclusive integer ranges and reverse links. Terms separated by whitespace
are combined with AND. Each term can occur in either title or text.

Text matching uses Unicode lowercase and Turkish normalization, including
`I/İ/ı → i`, `ş → s`, `ğ → g`, `ç → c`, `ö → o`, `ü → u`.
Exact metadata equality has its own typed matching rules.

`Query::matching` says how a term matches. A word is a run of letters and
digits in the folded text; anything else (space, punctuation, apostrophe)
is a boundary. A term that itself starts or ends with such a character needs
no boundary there: `Prefix` ".pdf" finds "rapor.pdf".

| `Match` | A term matches | Example |
| --- | --- | --- |
| `Prefix` (default) | at the start of a word | "kitap" finds "kitaplarımızdan", "ankara" finds "Ankara'nın" |
| `Word` | a whole word | "kartal" finds "(kartal)" and "kartal," but not "kartallar" |
| `Substring` | anywhere, inside words too | "tal" finds "kartal", "2024" finds "rapor2024" |

`Word` and `Prefix` use the word dictionary, without opening
documents, when the run has one and the term has two or more characters
(a very common term on a first page may still check documents, which is
faster there).
`Substring` checks candidates against the document text, and so does a
one-character `Word` or `Prefix` term.

`Query::hits` says what each `Hit` carries: `Hits::Full` (default) the whole
`document`; `Hits::Keys` only `key` and `version`, read from the index, so
no document is opened for the page. Fetch a document with `get` when it is
needed.

There is one search entry point. The query says the order and how exactly
matches are counted; the engine chooses the execution path, and every path
returns the same page.

| Method | Result |
| --- | --- |
| `search(&query)` | `Page` |
| `search_cancellable(&query, &token)` | `Page`, stops at cancellation |

| `Query` field | Values |
| --- | --- |
| `sort` | `Sort::Key` (default): key byte order. `Sort::Field { name, order }`: an integer field listed in `Options::sorted_fields`, `SortOrder::Asc` or `Desc`, ties in key order, documents without an integer value last |
| `count` | `Count::Fast` (default): stop when the page is full. `Count::Exact`: count every match |
| `offset`, `limit` | Key order: limit 1..1000. Field order: offset 0, limit 1..200, `Count::Fast` only |

`Page::total` is `MatchTotal::Exact(n)` when every match was counted, or
`MatchTotal::AtLeast(n)`, a proved lower bound, when a fast first page stopped
early. Display a lower bound as such ("50+"). Key order with `Count::Fast`,
offset 0 and limit up to 200 is the fast first-page path; any other key-order
query counts every match.

```rust
use siftwake::{Count, Query, Sort, SortOrder};

let mut query = Query::new("shared");
query.text = "project notes".into();
let first = db.search(&query)?; // first 50 in key order

query.sort = Sort::field("mtime", SortOrder::Desc); // newest 50
let newest = db.search(&query)?;

query.sort = Sort::Key;
query.count = Count::Exact; // exact total and any page
query.offset = 100;
let third = db.search(&query)?;
```

### Sorted fields

`Options::sorted_fields` lists the fields `Sort::Field` may use: at most 8,
each name 1..256 bytes, no duplicates. The default is `["mtime"]`. A query
sorting by an unlisted field is `Invalid`.

For each listed field, `maintain_idle` starts building an order cache per run
in the background (`mtime`: SWORD001 `order.idx`, others: SWSRT001
`sort-<crc32>.idx`); `wait_for_derived_indexes` waits for them. Until a run's
cache is built, that run is ranked exhaustively with the same results. When a
field leaves the list, the next maintenance removes its caches. Caches are
derived: a missing or damaged one is never used and is rebuilt.

A range filter over a listed field reads the values from its cache instead of
opening every document the text matched: list the fields you filter by often.
A cache takes 12 bytes per document.

### Diagnostics

`siftwake::diag::DiagnosticSearch` exposes execution settings and internal
read paths for measurements: `search_first_with_execution` and its
cancellable form (first page with explicit workers), `search_direct_slots`
and `search_grouped_slots`. `DiagnosticSnapshot::search_with_waits` reports a
snapshot read with its writer waits. They are key order only and are not
needed by applications.

## Snapshots

```rust
use siftwake::{Database, Query};

fn read_after_commit(db: &mut Database, query: &Query) -> siftwake::Result<()> {
    let reader = db.snapshot_reader()?;
    let snapshot = reader.acquire()?;
    let sequence = snapshot.sequence();
    let page = snapshot.search(query)?;
    assert_eq!(page.sequence, sequence);
    Ok(())
}
```

Move or clone a `SnapshotReader` into reader threads. Each acquired snapshot
pins its source files and keeps one sequence for its lifetime. Acquire a fresh
snapshot when a query should include newly committed changes. Release old
snapshots promptly so obsolete source files can be collected.

## Cancellation

Create one `CancelToken` per search request. Give a clone to the controller
and pass the token to `search_cancellable`, which returns the same pages as
`search` (same code, same limits). Calling `cancel()` is sticky
and causes cooperative checks to return `Error::Cancelled`. A new request
uses a new token. Cancellation timing depends on the current work unit.

## Maintenance and errors

| Call | Use |
| --- | --- |
| `poll_maintenance(budget)` | One maintenance step between writes; returns `Idle`, `Progressed` or `Pending`. A zero budget only probes for work. |
| `maintain_idle()` | While idle: flush, merge, publish, check, collect obsolete files, start derived cache builds. Can take much longer than a poll. |
| `wait_for_derived_indexes()` | Wait until every run has its derived caches (tests, comparisons). |
| `start_merge_all()` | Merge every run into as few as possible (one for up to about a million documents and 1 GiB of stored text), after a large load or from time to time. Returns at once; polls carry it out and `merge_all_running()` tells when it is over. Rewrites the files and needs free space for a second copy meanwhile. |
| `merge_all()` | The same, waiting for its end; then `maintain_idle`. |
| `Options::large_merges` | On by default: maintenance merges full runs (about 100,000 documents or 64 MiB each) into larger ones once eight have come together. `false` leaves that to `merge_all`. |
| `flush()` | Write the light WAL layer as a run now. |
| `check_integrity()` | Full integrity pass; source bytes are never repaired. |
| `stats()` | Counters, including derived cache bytes. |

Merges, revision reclamation, cache preparation and per-session switches of
the open-time settings are in `siftwake::diag` for tests and measurements.

| Error | Application response |
| --- | --- |
| `Conflict(key)` | Fetch the current document and resolve the update |
| `Invalid(message)` | Correct input or batch sizing |
| `Cancelled` | Drop the superseded search request |
| `Locked` | Route access through the existing database owner |
| `Corrupt(message)` | Surface the failure and follow the application's rebuild/recovery policy |
| `Poisoned` | Close and reopen, then inspect versions before retrying |
| `Io(error)` | Inspect the I/O outcome and reopen as required |

A failed commit after an I/O operation can have an uncertain durable outcome.
On reopen, inspect the document version before retrying the operation.
