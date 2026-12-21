use serde::Deserialize;
use serde_json::{Value, json};
use siftwake::diag::DiagnosticMaintenance;
use siftwake::{Database, Key, Mutation, Query};
use std::io::{self, BufRead, Read, Write};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Commit {
        mutations: Vec<Mutation>,
    },
    Get {
        key: Key,
    },
    Search {
        query: Query,
    },
    Compact,
    Flush,
    PollCompaction,
    WaitCompaction,
    Stats,
    /// Read every document and index on disk again and name what is damaged.
    Check,
}

fn execute(db: &mut Database, request: Request) -> siftwake::Result<Value> {
    Ok(match request {
        Request::Commit { mutations } => json!({"sequence": db.commit(mutations)?}),
        Request::Get { key } => serde_json::to_value(db.get(&key)?)?,
        Request::Search { query } => serde_json::to_value(db.search(&query)?)?,
        Request::Compact => serde_json::to_value(db.compact()?)?,
        Request::Flush => serde_json::to_value(db.flush()?)?,
        Request::PollCompaction => json!({"published": db.poll_compaction()?}),
        Request::WaitCompaction => json!({"published": db.wait_for_compaction()?}),
        Request::Stats => serde_json::to_value(db.stats()?)?,
        Request::Check => serde_json::to_value(db.check_now()?)?,
    })
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().ok_or(
        "usage: siftwake <database-directory> [--strict] [request.json | --stdio] | --format | --check | --backup <new-directory> | --recover <new-directory>",
    )?;
    let mut mode = args.next().unwrap_or_else(|| "--stdio".into());
    // --format reports the folder's storage format without opening or
    // locking it, so a host can check before it opens (or rebuilds).
    if mode == "--format" {
        if args.next().is_some() {
            return Err("too many arguments".into());
        }
        let result = match siftwake::storage_format(std::path::Path::new(&dir)) {
            Ok(format) => {
                json!({"format": format, "supported": siftwake::FORMAT_VERSION, "too_new": false})
            }
            Err(siftwake::Error::FormatTooNew(reason)) => json!({
                "format": null,
                "supported": siftwake::FORMAT_VERSION,
                "too_new": true,
                "reason": reason,
            }),
            Err(e) => return Err(e.into()),
        };
        println!("{}", json!({"ok": true, "result": result}));
        return Ok(());
    }
    // --recover only reads the first folder: a damaged one may not open.
    // Exit code 1 when something was lost.
    let new = if mode == "--backup" || mode == "--recover" {
        Some(args.next().ok_or("a new directory is missing")?)
    } else {
        None
    };
    if mode == "--recover" {
        if args.next().is_some() {
            return Err("too many arguments".into());
        }
        let report = siftwake::recover(dir, new.unwrap_or_default(), None)?;
        println!("{}", json!({"ok": true, "result": report}));
        if !report.is_complete() {
            return Err("not every document could be recovered".into());
        }
        return Ok(());
    }
    // --strict verifies every source and index completely before serving.
    let strict = mode == "--strict";
    if strict {
        mode = args.next().unwrap_or_else(|| "--stdio".into());
    }
    if args.next().is_some() {
        return Err("too many arguments".into());
    }
    let mut db = if strict {
        Database::open_with_options(
            dir,
            siftwake::Options {
                check: siftwake::Check::Strict,
                ..siftwake::Options::default()
            },
        )?
    } else {
        Database::open(dir)?
    };
    if let Some(to) = new {
        let report = db.snapshot_reader()?.acquire()?.backup(to, None)?;
        println!("{}", json!({"ok": true, "result": report}));
        return Ok(());
    }
    // --check reads every document and index again; exit code 1 on damage.
    if mode == "--check" {
        let report = db.check_now()?;
        println!("{}", json!({"ok": true, "result": report}));
        if !report.is_sound() {
            return Err("the database is damaged".into());
        }
        return Ok(());
    }
    if mode != "--stdio" {
        let request = serde_json::from_reader(std::fs::File::open(mode)?)?;
        println!(
            "{}",
            json!({"ok": true, "result": execute(&mut db, request)?})
        );
        return Ok(());
    }
    // JSON Lines is usable from Rust, Python and Node without a network service.
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut output = io::stdout().lock();
    loop {
        let mut line = String::new();
        let count = (&mut input)
            .take(96 * 1024 * 1024 + 1)
            .read_line(&mut line)?;
        if count == 0 {
            break;
        }
        if count > 96 * 1024 * 1024 {
            return Err("request line exceeds 96 MiB".into());
        }
        let response = match serde_json::from_str::<Request>(&line)
            .map_err(siftwake::Error::from)
            .and_then(|r| execute(&mut db, r))
        {
            Ok(result) => json!({"ok": true, "result": result}),
            Err(error) => json!({"ok": false, "error": error.to_string()}),
        };
        writeln!(output, "{response}")?;
        output.flush()?;
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
