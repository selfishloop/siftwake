//! Ranked vs unranked first pages on the C ABI slot (`frunner/files`).
//! `prepare` writes order and word caches; `measure` times the 41 cases.
use serde::Deserialize;
use serde_json::json;
use siftwake::{Database, FirstPage, MatchTotal, Query, Snapshot};
use std::time::Instant;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize, Clone)]
struct Case {
    text: String,
}
#[derive(Deserialize)]
struct Catalog {
    cases: Vec<Case>,
}

fn query(text: &str, limit: usize) -> Query {
    let mut q = Query::new("frunner");
    q.collection = Some("files".into());
    q.text = text.into();
    q.limit = limit;
    q
}

fn digest(p: &FirstPage) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(
        match p.total {
            MatchTotal::Exact(n) => format!("exact:{n}"),
            MatchTotal::AtLeast(n) => format!("atleast:{n}"),
        }
        .as_bytes(),
    );
    for d in &p.hits {
        h.update(d.document.key.id.as_bytes());
        h.update(&d.version.to_le_bytes());
        h.update(&crc32fast::hash(d.document.text.as_bytes()).to_le_bytes());
    }
    h.finalize()
}

/// The three timed paths of one case.
fn paths(s: &Snapshot, text: &str) -> Result<[(f64, u32); 3]> {
    let t = Instant::now();
    let a = s.search_first_hybrid(&query(text, 50), 200)?;
    let unranked = (ms(t), digest(&a));
    let t = Instant::now();
    let b = s.search_recent(&query(text, 50))?;
    let r50 = (ms(t), digest(&b));
    let t = Instant::now();
    let c = s.search_recent(&query(text, 200))?;
    let r200 = (ms(t), digest(&c));
    // The ranked page of 50 is the prefix of the ranked page of 200.
    assert!(b.hits.len() <= c.hits.len());
    for (x, y) in b.hits.iter().zip(&c.hits) {
        assert_eq!(x.document.key, y.document.key, "ranked prefix {text}");
    }
    let mut last = i64::MAX;
    for d in &c.hits {
        let m = d.document.fields.get("mtime").and_then(|v| v.as_i64()).unwrap_or(i64::MIN);
        assert!(m <= last, "ranked order {text}");
        last = m;
    }
    Ok([unranked, r50, r200])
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
    let dir = &args[2];
    match args[1].as_str() {
        "prepare" => {
            let mut db = Database::open(dir)?;
            let t = Instant::now();
            let order = db.prepare_order_indexes()?;
            let order_ms = ms(t);
            let t = Instant::now();
            let words = db.prepare_word_indexes()?;
            let words_ms = ms(t);
            let (private, peak) = memory();
            println!(
                "{}",
                json!({"phase":"prepare","order_ms":order_ms,"order_runs":order.runs,
                    "order_built":order.built,"order_bytes":order.bytes,"words_ms":words_ms,
                    "word_runs":words.runs,"word_bytes":words.built.bytes,
                    "word_documents":words.built.documents,"private_bytes_after":private,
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
            let (order_bytes, word_bytes) = (handle.order_index_bytes(), handle.word_index_bytes());
            let t1 = Instant::now();
            let s = handle.snapshot_reader()?.acquire()?;
            let first = s.search_recent(&query(&cases[0].text, 50))?;
            let first_ms = ms(t1);
            let (private, _) = memory();
            println!(
                "{}",
                json!({"phase":"open","arm":label,"block":block,"open_ms":open_ms,
                    "first_ranked_query_ms":first_ms,"order_index_bytes":order_bytes,
                    "word_index_bytes":word_bytes,"private_bytes_after_first":private,
                    "documents":s.document_count(),"first_digest":digest(&first)})
            );
            let mut digests = Vec::new();
            for c in &cases {
                let p = paths(&s, &c.text)?;
                digests.push([p[0].1, p[1].1, p[2].1]);
            }
            for _ in 0..2 {
                for c in &cases {
                    paths(&s, &c.text)?;
                }
            }
            println!(
                "{}",
                json!({"phase":"digests","arm":label,"block":block,"digests":digests})
            );
            for round in 0..samples {
                for n in 0..cases.len() {
                    let id = (n * 17 + round * 13 + block * 19) % cases.len();
                    let c = &cases[id];
                    let p = paths(&s, &c.text)?;
                    for (k, (_, d)) in p.iter().enumerate() {
                        assert_eq!(*d, digests[id][k], "digest {} path {k}", c.text);
                    }
                    println!(
                        "{}",
                        json!({"phase":"sample","arm":label,"block":block,"round":round,
                            "case":id,"text":c.text,"unranked_ms":p[0].0,
                            "ranked50_ms":p[1].0,"ranked200_ms":p[2].0})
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
