//! 50k streamed ingest (500/commit) + maintain_idle into an empty folder,
//! then a reopen and first result. Same corpus and payload in both builds.
#[allow(dead_code)]
#[path = "C:/Users/Serkan/Documents/ChatGPT/fdb/tools/bench_support/churn.rs"]
mod churn;

use churn::{Corpus, Result, Row, cpu_ms, emit, memory, start_memory_sampler};
use serde_json::json;
use siftwake::{Database, Guard, Mutation, Query};
use std::{fs, path::Path, time::Instant};

const N: usize = 50_000;
const BATCH: usize = 500;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn files(path: &Path) -> Result<serde_json::Value> {
    let mut by = std::collections::BTreeMap::<String, u64>::new();
    let mut total = 0;
    for f in fs::read_dir(path)? {
        let f = f?;
        let name = f.file_name().into_string().unwrap();
        let len = f.metadata()?.len();
        let kind = name.split_once('.').map_or("other".into(), |(_, s)| s.to_owned());
        *by.entry(kind).or_default() += len;
        total += len;
    }
    Ok(json!({"total":total,"by_suffix":by}))
}

fn query(text: &str) -> Query {
    let mut q = Query::new("shared");
    q.collection = Some("texts".into());
    q.text = text.into();
    q.limit = 50;
    q
}

fn main() -> Result<()> {
    let path = std::env::args().nth(1).expect("empty folder");
    let path = Path::new(&path);
    assert!(path.is_dir() && fs::read_dir(path)?.next().is_none(), "needs an empty folder");
    let mut corpus = Corpus::open()?;
    assert_eq!(corpus.index.entries.len(), N);
    if std::env::var_os("INGEST_CORPUS_ONLY").is_some() {
        let t = Instant::now();
        let mut bytes = 0usize;
        for id in 0..N {
            let d = corpus.document(id, &Row { body: id, revision: 0, version: 0 })?;
            bytes += d.text.len();
        }
        emit(json!({"mode":"corpus_only","ms":ms(t),"text_bytes":bytes}));
        return Ok(());
    }
    start_memory_sampler();
    let cpu = cpu_ms().unwrap();
    let start = Instant::now();
    let mut db = Database::open(path)?;
    let trace = std::env::var_os("INGEST_WRITE_TRACE").is_some();
    if trace {
        db.start_write_profile(1000)?;
    }
    let mut commits = Vec::new();
    for first in (0..N).step_by(BATCH) {
        let at = Instant::now();
        db.commit_streamed((first..first + BATCH).map(|id| {
            corpus
                .document(id, &Row { body: id, revision: 0, version: 0 })
                .map(|mut document| {
                    // Deterministic synthetic modification time, .NET ticks scale.
                    let ticks = 638_000_000_000_000_000i64
                        + ((id as i64).wrapping_mul(2_654_435_761) % 946_080_000) * 10_000_000;
                    document.fields.insert("mtime".into(), json!(ticks));
                    Mutation::Put { document, guard: Guard::Missing }
                })
                .map_err(|e| siftwake::Error::Invalid(e.to_string()))
        }))?;
        commits.push(ms(at));
    }
    let write_ms = ms(start);
    let write_memory = memory();
    #[cfg(feature = "timing")]
    {
        let spans = siftwake::timing::take();
        let mut v: Vec<_> = spans.iter().map(|(k, c)| (k.to_string(), c.elapsed_ns as f64 / 1e6, c.calls)).collect();
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        emit(json!({"mode":"timing","spans":v.iter().take(60).map(|(k,ms,n)| json!({"name":k,"ms":ms,"calls":n})).collect::<Vec<_>>()}));
    }
    if trace {
        let t = db.take_write_profile().expect("trace");
        let mut by: std::collections::BTreeMap<&str, (u64, u64, u64)> = Default::default();
        for f in &t.frames {
            for ph in &f.phases {
                let e = by.entry(ph.name).or_default();
                e.0 += ph.elapsed_ns;
                e.1 = e.1.max(ph.elapsed_ns);
                e.2 += 1;
            }
        }
        let total: u64 = t.frames.iter().map(|f| f.elapsed_ns).sum();
        emit(json!({"mode":"write_trace","frames":t.frames.len(),"dropped":t.dropped_frames,"frame_total_ms":total as f64/1e6,
            "phases":by.iter().map(|(k,(sum,max,n))| json!({"name":k,"total_ms":*sum as f64/1e6,"max_ms":*max as f64/1e6,"count":n})).collect::<Vec<_>>()}));
    }
    let maintain = Instant::now();
    let stats = db.maintain_idle()?;
    let maintain_ms = ms(maintain);
    assert_eq!(stats.documents, N);
    let total_ms = ms(start);
    let cpu_total = cpu_ms().unwrap() - cpu;
    let mut sorted = commits.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p = |q: f64| sorted[((q * sorted.len() as f64).ceil() as usize).max(1) - 1];
    let ingest_memory = memory();
    drop(db);
    let disk = files(path)?;
    let t = Instant::now();
    let mut db = Database::open(path)?;
    let open_ms = ms(t);
    let reader = db.snapshot_reader()?;
    let s = reader.acquire()?;
    let t = Instant::now();
    let page = s.search_first_hybrid(&query("olduğu"), 200)?;
    let first_ms = ms(t);
    let t = Instant::now();
    let rare = s.search_first_hybrid(&query("kendisine çıkacağını"), 200)?;
    let rare_ms = ms(t);
    emit(json!({"mode":"ingest","derived":cfg!(feature = "derived"),"documents":N,
        "write_ms":write_ms,"maintain_ms":maintain_ms,"total_ms":total_ms,"cpu_ms":cpu_total,
        "commit_p50_ms":p(0.5),"commit_p95_ms":p(0.95),"commit_max_ms":p(1.0),
        "runs":stats.segments,"disk":disk,"write_memory":write_memory,
        "ingest_memory":ingest_memory,"reopen_ms":open_ms,"first_olduğu_ms":first_ms,
        "first_hits":page.hits.len(),"rare_ms":rare_ms,"rare_hits":rare.hits.len(),
        "after_query_memory":memory()}));
    Ok(())
}
