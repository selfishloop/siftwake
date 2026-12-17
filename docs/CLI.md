# Local JSON Lines CLI

The executable is named `siftwake`. It opens one database directory,
executes requests in order, and writes one JSON response per request.

```powershell
cargo build --release --bin siftwake
.\target\release\siftwake.exe data/mydb --stdio
```

Before opening a folder written by another release, a host can ask for its
storage format. `--format` reads the manifest and source headers only: it
does not open, lock or change the folder, and works while another process
has it open.

```powershell
.\target\release\siftwake.exe data/mydb --format
```

```json
{"ok":true,"result":{"format":2,"supported":2,"too_new":false}}
```

`format` is 0 for a folder with no database yet. A folder newer than this
release gives `"too_new":true`, `"format":null` and a `reason`; open it with
a newer release, do not rebuild it. A missing folder exits with status 1.

A request file can contain formatted JSON.

```powershell
.\target\release\siftwake.exe data/mydb request.json
```

## Operations

| Operation | Input | Successful result |
| --- | --- | --- |
| `commit` | `mutations` array | Object containing `sequence` |
| `get` | `key` | Stored document and version, or `null` |
| `search` | `query` | Total (`{"exact":n}` or `{"at_least":n}`), sequence, hits (`key`, `version`, `document` or `null`) |
| `stats` | Operation only | Engine statistics |
| `flush` | Operation only | Statistics after delta flush |
| `compact` | Operation only | Statistics after flush and scheduling |
| `poll_compaction` | Operation only | `{"published":true/false}` |
| `wait_compaction` | Operation only | `{"published":true/false}` |

The query takes the same `sort`, `count`, `matching` and `hits` fields as
the Rust `Query` (`"count":"exact"` for an exact total;
`"sort":{"field":{"name":"mtime","order":"desc"}}` for newest first;
`"matching":"substring"` to match inside words; `"hits":"keys"` for keys
and versions only). The CLI opens with default options, so `mtime` is the
sortable field.

The CLI commits each request through `commit`: 1–10,000 mutations, each
document at most 32 MiB encoded, 64 MiB per request. Cancellation,
snapshot handles and the combined maintenance tick are exposed by the Rust API.
The request enum in [main.rs](../src/main.rs) defines accepted operations.

## Request example

```json
{"op":"commit","mutations":[{"op":"put","guard":{"kind":"missing"},"document":{"key":{"scope":"shared","collection":"documents","id":"notes"},"title":"Notes","text":"Searchable project notes","fields":{},"links":[]}}]}
{"op":"get","key":{"scope":"shared","collection":"documents","id":"notes"}}
{"op":"search","query":{"scope":"shared","collection":"documents","text":"project notes","offset":0,"limit":50}}
```

An update can use `{"kind":"version","version":1}` as its guard. A delete
mutation contains `key` and `guard`. In the example, a fresh database assigns
sequence and version 1 to the first commit.

## Responses and failures

Successful responses wrap the result in `{"ok":true,"result":...}`.
In stdio mode, a request error produces `{"ok":false,"error":"..."}`, and
subsequent requests can continue. Open failures and request-file failures
exit with status 1. A stdio request line is limited to 96 MiB.

Use `stats` to inspect logical source and index bytes. Measure retained files
and OS process memory separately when diagnosing disk or RAM.

[Rust API](API.md) · [Engine contracts](ENGINE.md)
