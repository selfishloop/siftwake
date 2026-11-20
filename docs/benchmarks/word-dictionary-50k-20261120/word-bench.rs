//! Word dictionary A/B on an existing slot. `measure` opens, warms and times
//! the 41 catalog cases; `prepare` writes dictionaries for current runs.
use serde::Deserialize;
use serde_json::json;
use siftwake::{Database, MatchTotal, Query, Snapshot};
use std::time::Instant;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize, Clone)]
struct Case {
    text: String,
    offset: usize,
    limit: usize,
}
#[derive(Deserialize)]
struct Catalog {
    cases: Vec<Case>,
}

fn query(text: &str, offset: usize, limit: usize) -> Query {
    let mut q = Query::new("shared");
    q.collection = Some("texts".into());
    q.text = text.into();
    q.offset = offset;
    q.limit = limit;
    q
}

fn digest(total: String, hits: &[siftwake::StoredDocument]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(total.as_bytes());
    for d in hits {
        h.update(d.document.key.id.as_bytes());
        h.update(&d.version.to_le_bytes());
        h.update(&crc32fast::hash(d.document.text.as_bytes()).to_le_bytes());
    }
    h.finalize()
}

fn first(db: &Snapshot, c: &Case) -> Result<u32> {
    let p = db.search_first_hybrid(&query(&c.text, 0, 50), 200)?;
    let total = match p.total {
        MatchTotal::Exact(n) => format!("exact:{n}"),
        MatchTotal::AtLeast(n) => format!("atleast:{n}"),
    };
    Ok(digest(total, &p.hits))
}
fn exact(db: &Snapshot, c: &Case) -> Result<u32> {
    let p = db.search(&query(&c.text, c.offset, c.limit))?;
    Ok(digest(format!("{}", p.total), &p.hits))
}

#[cfg(windows)]
fn memory() -> (usize, usize) {
    #[repr(C)]
    struct Counters {
        cb: u32,
        faults: u32,
        peak_ws: usize,
        ws: usize,
        a: usize,
        b: usize,
        c: usize,
        d: usize,
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn GetProcessMemoryInfo(p: *mut std::ffi::c_void, i: *mut Counters, cb: u32) -> i32;
    }
    let mut c: Counters = unsafe { std::mem::zeroed() };
    c.cb = std::mem::size_of::<Counters>() as u32;
    assert_ne!(unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) }, 0);
    (c.private, c.peak_pagefile)
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mode = args[1].as_str();
    let dir = &args[2];
    match mode {
        "prepare" => {
            let t = Instant::now();
            let mut db = Database::open(dir)?;
            let open_ms = ms(t);
            let t = Instant::now();
            let r = db.prepare_word_indexes()?;
            let prepare_ms = ms(t);
            let (private, peak) = memory();
            println!(
                "{}",
                json!({"phase":"prepare","open_ms":open_ms,"prepare_ms":prepare_ms,
                    "runs":r.runs,"attached":r.attached,"ready_after_reopen":r.ready_after_reopen,
                    "documents":r.built.documents,"tokens":r.built.tokens,"grams":r.built.grams,
                    "word_postings":r.built.word_postings,"gram_postings":r.built.gram_postings,
                    "bytes":r.built.bytes,"private_bytes_after":private,
                    "os_lifetime_peak_private_commit_bytes":peak})
            );
        }
        "measure" => {
            let catalog: Catalog = serde_json::from_slice(&std::fs::read(&args[3])?)?;
            let label = &args[4];
            let samples: usize = args[5].parse()?;
            let block: usize = args[6].parse()?;
            let cases = catalog.cases;
            assert_eq!(cases.len(), 41);
            let t = Instant::now();
            let mut handle = Database::open(dir)?;
            let open_ms = ms(t);
            let word_bytes = handle.word_index_bytes();
            let t1 = Instant::now();
            let db = handle.snapshot_reader()?.acquire()?;
            let d0 = first(&db, &cases[0])?;
            let first_query_ms = ms(t1);
            let (private, _) = memory();
            println!(
                "{}",
                json!({"phase":"open","arm":label,"block":block,"open_ms":open_ms,
                    "first_query_ms":first_query_ms,"open_to_first_ms":open_ms+first_query_ms,
                    "word_index_bytes":word_bytes,"private_bytes_after_first":private,
                    "first_digest":d0})
            );
            let mut digests = Vec::new();
            for c in &cases {
                digests.push((first(&db, c)?, exact(&db, c)?));
            }
            for _ in 0..2 {
                for c in &cases {
                    first(&db, c)?;
                    exact(&db, c)?;
                }
            }
            println!(
                "{}",
                json!({"phase":"digests","arm":label,"block":block,
                    "first":digests.iter().map(|d| d.0).collect::<Vec<_>>(),
                    "exact":digests.iter().map(|d| d.1).collect::<Vec<_>>()})
            );
            for round in 0..samples {
                for n in 0..cases.len() {
                    let id = (n * 17 + round * 13 + block * 19) % cases.len();
                    let c = &cases[id];
                    let t = Instant::now();
                    let d = first(&db, c)?;
                    let f = ms(t);
                    assert_eq!(d, digests[id].0, "first digest {}", c.text);
                    let t = Instant::now();
                    let d = exact(&db, c)?;
                    let e = ms(t);
                    assert_eq!(d, digests[id].1, "exact digest {}", c.text);
                    println!(
                        "{}",
                        json!({"phase":"sample","arm":label,"block":block,"round":round,
                            "case":id,"text":c.text,"first_ms":f,"exact_ms":e})
                    );
                }
            }
            let (private, peak) = memory();
            println!(
                "{}",
                json!({"phase":"done","arm":label,"block":block,"private_bytes":private,
                    "os_lifetime_peak_private_commit_bytes":peak})
            );
        }
        _ => return Err("mode".into()),
    }
    Ok(())
}
