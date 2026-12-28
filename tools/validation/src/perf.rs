//! Speed, scale, concurrency, churn and long runs. Documents are generated
//! outside of the measured time. Marker words have known counts, so every
//! measured query is checked as well.
use crate::{Result, data::*, process::*};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use siftwake::{diag::DiagnosticInfo, *};
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{Hash, Hasher},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Matches of the marker `qadet{K}zor`: K documents; `qoran{d}zor`: every dth.
const COUNTS: [usize; 5] = [1, 10, 100, 1000, 10_000];
const SHARES: [usize; 3] = [100, 10, 2];

fn markers(id: usize, n: usize) -> String {
    let mut s = String::new();
    for k in COUNTS {
        if n > k && id.is_multiple_of(n / k) && id / (n / k) < k {
            s.push_str(&format!(" qadet{k}zor"));
        }
    }
    for d in SHARES {
        if id.is_multiple_of(d) {
            s.push_str(&format!(" qoran{d}zor"));
        }
    }
    s
}
fn marked(id: usize, n: usize, bytes: usize) -> Document {
    let bytes = if bytes == 0 {
        mixed_bytes(id, 1).min(65_536)
    } else {
        bytes
    };
    let mut d = document(id, 1, bytes);
    d.text.push_str(&markers(id, n));
    d
}
/// (label, term, matches)
fn queries(n: usize) -> Vec<(String, String, usize)> {
    let mut out = vec![("zero".into(), "qyokboylezor".into(), 0)];
    for k in COUNTS.into_iter().filter(|k| n > *k) {
        out.push((format!("{k} hits"), format!("qadet{k}zor"), k));
    }
    for d in SHARES {
        out.push((
            format!("{}%", 100 / d),
            format!("qoran{d}zor"),
            n.div_ceil(d),
        ));
    }
    out
}

fn quantiles(mut v: Vec<f64>) -> Value {
    if v.is_empty() {
        return Value::Null;
    }
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() as f64 * q) as usize).min(v.len() - 1)];
    json!({"n": v.len(), "p50": at(0.5), "p95": at(0.95), "p99": at(0.99),
        "p999": at(0.999), "max": at(1.0)})
}
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}
fn disk(dir: &Path) -> f64 {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    files
        .filter_map(|f| f.metadata().ok())
        .map(|m| m.len() as f64)
        .sum()
}
pub trait Engine {
    fn commit(&mut self, docs: &[Document]) -> Result<()>;
    fn finish(&mut self) -> Result<()>;
    /// Commits since the last call that took at least this long, with their steps.
    fn long(&mut self, _least: Duration) -> Result<Vec<Value>> {
        Ok(vec![])
    }
    /// (hits on the page, total when counted)
    fn query(&self, term: &str, how: How) -> Result<(usize, Option<usize>)>;
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum How {
    One,
    Ten,
    Hundred,
    Count,
    Newest,
    Filter,
    Prefix,
    Substring,
    /// The best matches first, for whole words and for starts of words.
    Best,
    BestPrefix,
}
const HOWS: [How; 8] = [
    How::One,
    How::Ten,
    How::Hundred,
    How::Count,
    How::Newest,
    How::Filter,
    How::Prefix,
    How::Substring,
];
impl How {
    pub fn limit(self) -> usize {
        match self {
            How::One => 1,
            How::Ten => 10,
            How::Hundred => 100,
            _ => 50,
        }
    }
}

fn open(dir: &Path, light: bool) -> Result<Database> {
    let options = Options {
        streamed_wal_layer: light || crate::light(),
        ..Options::default()
    };
    Ok(Database::open_with_options(dir, options)?)
}
fn query_of(term: &str, how: How) -> Query {
    let mut q = Query::new("shared");
    q.text = term.into();
    q.matching = Match::Word;
    q.hits = Hits::Keys;
    q.limit = how.limit();
    match how {
        How::Count => q.count = Count::Exact,
        How::Newest => q.sort = Sort::field("mtime", SortOrder::Desc),
        How::Filter => {
            q.ranges.push(Range {
                field: "size".into(),
                min: 1 << 29,
                max: i64::MAX,
            });
        }
        How::Prefix | How::BestPrefix => {
            q.text = term[..term.len() - 2].into();
            q.matching = Match::Prefix;
        }
        How::Substring => {
            q.text = term[1..term.len() - 1].into();
            q.matching = Match::Substring;
        }
        _ => {}
    }
    if matches!(how, How::Best | How::BestPrefix) {
        q.sort = Sort::Relevance;
    }
    q
}
fn put(document: Document) -> Mutation {
    Mutation::Put {
        document,
        guard: Guard::Any,
    }
}
fn delete(id: usize) -> Mutation {
    Mutation::Delete {
        key: key(id),
        guard: Guard::Any,
    }
}
struct Ours(Database);
impl Engine for Ours {
    fn long(&mut self, least: Duration) -> Result<Vec<Value>> {
        let trace = DiagnosticInfo::take_write_profile(&mut self.0);
        let mut long = vec![];
        for f in trace.into_iter().flat_map(|t| t.frames) {
            if f.elapsed_ns >= least.as_nanos() as u64 {
                let phases = f.phases.iter().filter(|p| p.elapsed_ns > 10_000_000);
                let phases: Vec<_> = (phases.map(|p| (p.name, p.elapsed_ns / 1_000_000))).collect();
                long.push(json!({"long_ms": f.elapsed_ns / 1_000_000,
                    "segments": self.0.stats()?.segments, "phases": phases}));
            }
        }
        DiagnosticInfo::start_write_profile(&mut self.0, 16)?;
        Ok(long)
    }
    fn commit(&mut self, docs: &[Document]) -> Result<()> {
        self.0.commit(docs.iter().cloned().map(put))?;
        Ok(())
    }
    fn finish(&mut self) -> Result<()> {
        self.0.maintain_idle()?;
        self.0.wait_for_derived_indexes()?;
        Ok(())
    }
    fn query(&self, term: &str, how: How) -> Result<(usize, Option<usize>)> {
        let page = self.0.search(&query_of(term, how))?;
        Ok((
            page.hits.len(),
            page.total.is_exact().then(|| page.total.count()),
        ))
    }
}

/// FTS5 with external content, WAL and a sync per commit.
struct Lite {
    db: Connection,
    trigram: bool,
}
impl Lite {
    fn open(dir: &Path, trigram: bool) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let db = Connection::open(dir.join("lite.db"))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA cache_size=-32768;",
        )?;
        let tokenizer = if trigram {
            "trigram"
        } else {
            "unicode61 remove_diacritics 2"
        };
        db.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS docs(id INTEGER PRIMARY KEY, collection TEXT,
               title TEXT, body TEXT, fields TEXT, mtime INTEGER, size INTEGER);
             CREATE INDEX IF NOT EXISTS by_mtime ON docs(mtime);
             CREATE INDEX IF NOT EXISTS by_size ON docs(size);
             CREATE VIRTUAL TABLE IF NOT EXISTS fts USING fts5(title, body,
               content='docs', content_rowid='id', tokenize='{tokenizer}');"
        ))?;
        Ok(Self { db, trigram })
    }
    fn ids(&self, sql: &str, term: &str) -> Result<usize> {
        let mut statement = self.db.prepare_cached(sql)?;
        let mut rows = statement.query([term])?;
        let (mut n, mut sum) = (0, 0i64);
        while let Some(row) = rows.next()? {
            n += 1;
            sum ^= row.get::<_, i64>(0)?;
        }
        std::hint::black_box(sum);
        Ok(n)
    }
}
impl Engine for Lite {
    fn commit(&mut self, docs: &[Document]) -> Result<()> {
        let t = self.db.transaction()?;
        {
            let mut old = t.prepare_cached(
                "INSERT INTO fts(fts, rowid, title, body)
                 SELECT 'delete', id, title, body FROM docs WHERE id=?1",
            )?;
            let mut row =
                t.prepare_cached("INSERT OR REPLACE INTO docs VALUES(?1,?2,?3,?4,?5,?6,?7)")?;
            let mut fts = t.prepare_cached("INSERT INTO fts(rowid,title,body) VALUES(?1,?2,?3)")?;
            for d in docs {
                let id: i64 = d.key.id.parse()?;
                old.execute([id])?;
                row.execute(params![
                    id,
                    d.key.collection,
                    d.title,
                    d.text,
                    serde_json::to_string(&d.fields)?,
                    d.fields.get("mtime").and_then(Value::as_i64),
                    d.fields["size"].as_i64()
                ])?;
                fts.execute(params![id, d.title, d.text])?;
            }
        }
        Ok(t.commit()?)
    }
    fn finish(&mut self) -> Result<()> {
        self.db.execute_batch(
            "INSERT INTO fts(fts) VALUES('optimize'); PRAGMA wal_checkpoint(TRUNCATE);",
        )?;
        Ok(())
    }
    fn query(&self, term: &str, how: How) -> Result<(usize, Option<usize>)> {
        let first = format!(
            "SELECT rowid FROM fts WHERE fts MATCH ?1 ORDER BY rowid LIMIT {}",
            how.limit()
        );
        let quoted = format!("\"{term}\"");
        let hits = match how {
            How::One | How::Ten | How::Hundred => self.ids(&first, &quoted)?,
            How::Count => {
                let hits = self.ids(&first, &quoted)?;
                let total: i64 = self
                    .db
                    .prepare_cached("SELECT count(*) FROM fts WHERE fts MATCH ?1")?
                    .query_row([&quoted], |r| r.get(0))?;
                return Ok((hits, Some(total as usize)));
            }
            How::Newest => self.ids(
                "SELECT d.id FROM fts JOIN docs d ON d.id=fts.rowid WHERE fts MATCH ?1
                 ORDER BY d.mtime DESC, d.id LIMIT 50",
                &quoted,
            )?,
            How::Filter => self.ids(
                "SELECT d.id FROM fts JOIN docs d ON d.id=fts.rowid
                 WHERE fts MATCH ?1 AND d.size>=536870912 ORDER BY fts.rowid LIMIT 50",
                &quoted,
            )?,
            How::Prefix if self.trigram => {
                self.ids(&first, &format!("\"{}\"", &term[..term.len() - 2]))?
            }
            How::Prefix => self.ids(&first, &format!("{}*", &term[..term.len() - 2]))?,
            How::Substring => self.ids(&first, &format!("\"{}\"", &term[1..term.len() - 1]))?,
            How::Best | How::BestPrefix => return Err("not ranked here".into()),
        };
        Ok((hits, None))
    }
}

fn engine(name: &str, dir: &Path) -> Result<Box<dyn Engine>> {
    Ok(match name {
        "siftwake" => Box::new(Ours(open(dir, false)?)),
        "tantivy" => Box::new(crate::tantivy_arm::Tantivy::open(dir)?),
        "sqlite" => Box::new(Lite::open(dir, false)?),
        "sqlite-trigram" => Box::new(Lite::open(dir, true)?),
        _ => return Err("engine".into()),
    })
}

/// Commits of a load at least this long are told with their steps, on stderr.
const LONG: Duration = Duration::from_millis(250);

/// Bulk load, then maintenance, then a cold and a warm open.
pub fn load(dir: &str, name: &str, n: usize, bytes: usize, batch: usize) -> Result<()> {
    let dir = Path::new(dir);
    let _ = std::fs::remove_dir_all(dir);
    let mut db = engine(name, dir)?;
    db.long(LONG)?;
    let began = Instant::now();
    let (mut commits, mut text) = (vec![], 0usize);
    let base = memory();
    let (w0, mut busy, mut cpu_busy, mut largest) = (written(), 0.0, 0.0, 0f64);
    let ids: Vec<usize> = (0..n).collect();
    for part in ids.chunks(batch) {
        let docs: Vec<_> = part.iter().map(|&i| marked(i, n, bytes)).collect();
        text += docs
            .iter()
            .map(|d| d.text.len() + d.title.len())
            .sum::<usize>();
        let (t, c) = (Instant::now(), cpu());
        db.commit(&docs)?;
        commits.push(ms(t));
        for long in db.long(LONG)? {
            eprintln!(
                "{}",
                json!({"at_s": began.elapsed().as_secs_f64(), "commit": commits.len(), "long": long})
            );
        }
        busy += t.elapsed().as_secs_f64();
        cpu_busy += cpu() - c;
        if commits.len().is_multiple_of(20) {
            largest = largest.max(disk(dir));
        }
    }
    let loaded = memory();
    let t = Instant::now();
    db.finish()?;
    let maintain = t.elapsed().as_secs_f64();
    let after = memory();
    let bytes_written = written() - w0;
    drop(db);
    let size = disk(dir);
    drop_caches();
    let t = Instant::now();
    let db = engine(name, dir)?;
    let open_cold = ms(t);
    let mut wrong = vec![];
    for (label, term, count) in queries(n) {
        if db.query(&term, How::Count)?.1 != Some(count) {
            wrong.push(label);
        }
    }
    drop(db);
    let t = Instant::now();
    drop(engine(name, dir)?);
    let open_warm = ms(t);
    let mb = text as f64 / 1e6;
    println!(
        "{}",
        json!({"mode": "load", "engine": name, "documents": n, "bytes_per_document": bytes,
            "batch": batch, "text_mb": mb, "load_s": busy, "documents_per_s": n as f64 / busy,
            "mb_per_s": mb / busy, "cpu_ms_per_document": cpu_busy * 1000.0 / n as f64,
            "maintenance_s": maintain, "commit_ms": quantiles(commits), "disk_mb": size / 1e6,
            "largest_disk_seen_mb": largest / 1e6, "written_mb": bytes_written / 1e6,
            "write_amplification": bytes_written / text as f64, "open_cold_ms": open_cold,
            "open_warm_ms": open_warm, "memory_before": base, "memory_loaded": loaded,
            "memory_maintained": after, "wrong_counts": wrong,
            "status": if wrong.is_empty() { "PASS" } else { "FAIL" }})
    );
    Ok(())
}

/// Counted this far: one more than a page tells that the page is full.
const FILTERED_MOST: usize = 50;
/// Documents with the term that also pass the filter of `How::Filter`.
fn filtered(term: &str, n: usize) -> usize {
    (0..n)
        .filter(|&id| markers(id, n).split(' ').any(|word| word == term))
        .filter(|&id| document(id, 1, 0).fields["size"].as_i64() >= Some(1 << 29))
        .take(FILTERED_MOST + 1)
        .count()
}

/// Memory of a process that only opens a database written by `load` and
/// searches it: while it is open, after each kind of search, and once closed.
/// `peak` is that of the step. With `RAM_KEEP` set the process ends with the
/// database open, so that a heap profiler lists what an open one holds;
/// `RAM_STEPS` is how many kinds of search run.
pub fn ram(dir: &str, name: &str, n: usize) -> Result<()> {
    let mut steps = vec![json!({"after": "start", "memory": memory()})];
    reset_peak();
    let db = engine(name, Path::new(dir))?;
    steps.push(json!({"after": "open", "memory": memory(), "heap": heap()}));
    let mut wrong = 0;
    let most = std::env::var("RAM_STEPS").map_or(usize::MAX, |s| s.parse().unwrap());
    let hows = HOWS.into_iter().chain([How::Best, How::BestPrefix]);
    for how in hows.take(most) {
        if how == How::Substring && matches!(name, "sqlite" | "tantivy")
            || matches!(how, How::Best | How::BestPrefix) && name == "sqlite"
        {
            continue;
        }
        reset_peak();
        for (_, term, count) in queries(n) {
            let hits = db.query(&term, how)?.0;
            if how != How::Filter && hits != count.min(how.limit()) {
                wrong += 1;
            }
        }
        steps.push(json!({"after": format!("{how:?}"), "memory": memory(), "heap": heap()}));
    }
    if std::env::var_os("RAM_KEEP").is_some() {
        std::mem::forget(db);
    } else {
        drop(db);
        steps.push(json!({"after": "closed", "memory": memory(), "heap": heap()}));
    }
    println!(
        "{}",
        json!({"mode": "ram", "engine": name, "documents": n, "steps": steps, "wrong": wrong,
            "status": if wrong == 0 { "PASS" } else { "FAIL" }})
    );
    Ok(())
}

/// Every query cold and warm on a database written by `load`.
pub fn search(dir: &str, name: &str, n: usize, repeats: usize) -> Result<()> {
    let dir = Path::new(dir);
    let mut rows = vec![];
    for (label, term, count) in queries(n) {
        for how in HOWS {
            if how == How::Substring && matches!(name, "sqlite" | "tantivy") {
                continue;
            }
            // Cold: nothing of the files in memory, a new handle.
            drop_caches();
            let db = engine(name, dir)?;
            let t = Instant::now();
            let (hits, total) = db.query(&term, how)?;
            let cold = ms(t);
            let count = if how == How::Filter {
                filtered(&term, n)
            } else {
                count
            };
            let right = hits == count.min(how.limit())
                && (total.is_none_or(|t| t == count)
                    || how == How::Filter && count > FILTERED_MOST);
            let mut warm = vec![];
            let (c, start) = (cpu(), Instant::now());
            for _ in 0..repeats {
                let t = Instant::now();
                std::hint::black_box(db.query(&term, how)?);
                warm.push(ms(t));
                if start.elapsed() > Duration::from_secs(3) {
                    break;
                }
            }
            let cpu_ms = (cpu() - c) * 1000.0 / warm.len() as f64;
            rows.push(
                json!({"query": label, "how": format!("{how:?}"), "hits": hits,
                "right": right, "cold_ms": cold, "warm_ms": quantiles(warm), "cpu_ms": cpu_ms}),
            );
        }
    }
    let wrong = rows.iter().filter(|r| r["right"] == false).count();
    println!(
        "{}",
        json!({"mode": "search", "engine": name, "documents": n, "memory": memory(), "rows": rows,
            "status": if wrong == 0 { "PASS" } else { "FAIL" }})
    );
    Ok(())
}

/// Range filters of several widths over a field with a different value in
/// almost every document. `found` identifies the keys and totals, to compare
/// two versions on one database.
pub fn range(dir: &str, n: usize, repeats: usize) -> Result<()> {
    let db = open(Path::new(dir), false)?;
    let (before, mut rows) = (memory(), vec![]);
    for term in ["", "qadet1000zor", "qoran100zor", "qoran2zor"] {
        for per_mille in [1i64, 10, 100, 500] {
            for how in [How::Hundred, How::Count, How::Newest] {
                let mut q = query_of(term, how);
                q.ranges.push(Range {
                    field: "size".into(),
                    min: 1 << 29,
                    max: (1 << 29) + (1 << 30) / 1000 * per_mille,
                });
                let mut times = vec![];
                let mut found = 0u64;
                let start = Instant::now();
                for _ in 0..repeats {
                    let t = Instant::now();
                    let page = db.search(&q)?;
                    times.push(ms(t));
                    let keys: Vec<_> = page.hits.iter().map(|h| h.key.id.as_str()).collect();
                    let exact = page.total.is_exact().then(|| page.total.count());
                    let mut hash = std::hash::DefaultHasher::new();
                    (keys, exact).hash(&mut hash);
                    found = hash.finish();
                    if start.elapsed() > Duration::from_secs(2) {
                        break;
                    }
                }
                rows.push(
                    json!({"term": term, "per_mille": per_mille, "how": format!("{how:?}"),
                    "ms": quantiles(times), "found": found}),
                );
            }
        }
    }
    println!(
        "{}",
        json!({"mode": "range", "documents": n, "before": before, "memory": memory(),
            "rows": rows, "status": "PASS"})
    );
    Ok(())
}

/// Small commits onto a loaded database.
pub fn commit(
    dir: &str,
    name: &str,
    n: usize,
    batch: usize,
    seconds: u64,
    light: bool,
) -> Result<()> {
    let dir = Path::new(dir);
    let mut db: Box<dyn Engine> = if light {
        Box::new(Ours(open(dir, true)?))
    } else {
        engine(name, dir)?
    };
    let mut r = Rng::new(batch as u64, std::process::id().into());
    let (mut times, mut version) = (vec![], 1000);
    let (start, w) = (Instant::now(), written());
    let (mut busy, mut cpus) = (0.0, 0.0);
    while start.elapsed() < Duration::from_secs(seconds) || times.len() < 5 {
        version += 1;
        let mut ids = BTreeSet::new();
        while ids.len() < batch {
            ids.insert(n + r.below(n.max(batch * 4)));
        }
        let docs: Vec<_> = ids.iter().map(|&i| document(i, version, 1000)).collect();
        let (t, c) = (Instant::now(), cpu());
        if let Err(e) = db.commit(&docs) {
            println!(
                "{}",
                json!({"mode": "commit", "engine": name, "batch": batch, "light_wal": light,
                    "status": "UNSUPPORTED", "error": e.to_string()})
            );
            return Ok(());
        }
        times.push(ms(t));
        busy += t.elapsed().as_secs_f64();
        cpus += cpu() - c;
    }
    let k = times.len() as f64;
    println!(
        "{}",
        json!({"mode": "commit", "engine": name, "light_wal": light, "batch": batch,
            "commits_per_s": k / busy, "documents_per_s": k * batch as f64 / busy,
            "ms": quantiles(times), "cpu_ms_per_commit": cpus * 1000.0 / k,
            "written_kb_per_commit": (written() - w) / 1e3 / k, "status": "PASS"})
    );
    Ok(())
}

/// Searches from many threads, beside a writer if asked.
pub fn concurrent(dir: &str, n: usize, readers: usize, seconds: u64, writes: bool) -> Result<()> {
    let mut db = open(Path::new(dir), false)?;
    let reader = db.snapshot_reader()?;
    let stop = AtomicBool::new(false);
    let wrong = AtomicU64::new(0);
    let (qs, before) = (queries(n), memory());
    let c = cpu();
    let (times, commits) = std::thread::scope(|s| -> Result<_> {
        let jobs: Vec<_> = (0..readers)
            .map(|k| {
                let (reader, stop, wrong, qs) = (reader.clone(), &stop, &wrong, &qs);
                s.spawn(move || {
                    let mut r = Rng::new(k as u64, 77);
                    let mut times = vec![];
                    while !stop.load(Ordering::Relaxed) {
                        let (_, term, count) = &qs[r.below(qs.len())];
                        let how = [
                            How::Ten,
                            How::Count,
                            How::Newest,
                            How::Prefix,
                            How::Substring,
                        ][r.below(5)];
                        let t = Instant::now();
                        let page = reader
                            .acquire()
                            .and_then(|s| s.search(&query_of(term, how)));
                        times.push(ms(t));
                        // The writer only touches documents without markers.
                        let right = page.is_ok_and(|p| {
                            p.hits.len() == (*count).min(how.limit())
                                && (!p.total.is_exact() || p.total.count() == *count)
                        });
                        wrong.fetch_add(u64::from(!right), Ordering::Relaxed);
                    }
                    times
                })
            })
            .collect();
        let (mut commits, mut version, mut r) = (vec![], 5000, Rng::new(3, 3));
        let start = Instant::now();
        let mut result = Ok(());
        while start.elapsed() < Duration::from_secs(seconds) && result.is_ok() {
            if !writes {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            version += 1;
            let at = n + r.below(n);
            let work: Vec<_> = (at..at + 50)
                .map(|id| {
                    if id % 5 == 4 {
                        delete(id)
                    } else {
                        put(document(id, version, 1000))
                    }
                })
                .collect();
            let t = Instant::now();
            result = db.commit(work).map(drop);
            commits.push(ms(t));
            result = result.and_then(|()| db.poll_maintenance(Duration::from_millis(5)).map(drop));
        }
        stop.store(true, Ordering::Relaxed);
        result?;
        Ok((
            jobs.into_iter()
                .map(|j| j.join().unwrap())
                .collect::<Vec<_>>(),
            commits,
        ))
    })?;
    let per: Vec<usize> = times.iter().map(Vec::len).collect();
    let total: usize = per.iter().sum();
    let wrong = wrong.into_inner();
    println!(
        "{}",
        json!({"mode": "concurrent", "light_wal": crate::light(), "documents": n, "readers": readers, "writer": writes,
            "cpus": std::thread::available_parallelism()?.get(),
            "queries_per_s": total as f64 / seconds as f64,
            "slowest_thread": per.iter().min(), "fastest_thread": per.iter().max(),
            "ms": quantiles(times.concat()), "commit_ms": quantiles(commits),
            "cpu_ms_per_query": (cpu() - c) * 1000.0 / total as f64,
            "memory_before": before, "memory_after": memory(), "wrong": wrong,
            "status": if wrong == 0 { "PASS" } else { "FAIL" }})
    );
    Ok(())
}

/// Versions of every document; content is a function of (id, version).
struct Live(Vec<u32>);
impl Live {
    fn doc(&self, id: usize) -> Document {
        let v = self.0[id];
        // Grows with its version, as edited documents do.
        document(id, u64::from(v), 300 + (v as usize).min(40) * 40 + id % 700)
    }
    fn count(&self) -> usize {
        self.0.iter().filter(|v| **v != 0).count()
    }
    /// Wrong documents among every `step`th.
    fn verify(&self, db: &Database, step: usize) -> Result<u64> {
        let have = db.stats()?.documents;
        if have != self.count() {
            return Err(format!("{have} documents, expected {}", self.count()).into());
        }
        let mut wrong = 0;
        for id in (0..self.0.len()).step_by(step) {
            wrong += u64::from(match db.get(&key(id))? {
                None => self.0[id] != 0,
                Some(s) => self.0[id] == 0 || s.document != self.doc(id),
            });
        }
        Ok(wrong)
    }
}

fn probe(db: &Database) -> Result<Value> {
    let mut out = BTreeMap::new();
    for (name, text, matching) in [
        ("word", "rapor", Match::Word),
        ("prefix", "ist", Match::Prefix),
        ("substring", "apor", Match::Substring),
        ("rare_substring", "k1f3", Match::Substring),
    ] {
        let mut q = Query::new("shared");
        q.text = text.into();
        q.matching = matching;
        q.hits = Hits::Keys;
        let mut t = vec![];
        for _ in 0..30 {
            let s = Instant::now();
            db.search(&q)?;
            t.push(ms(s));
        }
        out.insert(name, quantiles(t)["p50"].clone());
    }
    Ok(json!(out))
}

/// Insert, update, delete, reinsert, grow, reopen, maintain; every document
/// is compared after each round.
pub fn churn(dir: &str, n: usize, rounds: usize) -> Result<()> {
    let dir = Path::new(dir);
    let _ = std::fs::remove_dir_all(dir);
    let mut db = open(dir, false)?;
    let mut live = Live(vec![0; n * 2]);
    let mut r = Rng::new(n as u64, 21);
    let (w0, mut text) = (written(), 0f64);
    let mut wrong = 0;
    for round in 0..rounds {
        let steps = [
            ("insert", if round == 0 { n } else { 0 }),
            ("update", n / 2),
            ("delete", n * 3 / 10),
            ("reinsert", n * 3 / 10),
            ("grow", n / 5),
        ];
        for (step, count) in steps.into_iter().filter(|s| s.1 != 0) {
            let (mut busy, mut done, mut next) = (0.0, 0, 0);
            while done < count {
                let mut ids = BTreeSet::new();
                while ids.len() < 1000.min(count - done) {
                    let id = if step == "insert" {
                        next += 1;
                        next - 1
                    } else {
                        r.below(live.0.len())
                    };
                    if (live.0[id] == 0) == matches!(step, "insert" | "reinsert") {
                        ids.insert(id);
                    }
                }
                let mut work = vec![];
                for id in ids {
                    if step == "delete" {
                        live.0[id] = 0;
                        work.push(delete(id));
                    } else {
                        live.0[id] += if step == "grow" { 10 } else { 1 + round as u32 };
                        let d = live.doc(id);
                        text += d.text.len() as f64;
                        work.push(put(d));
                    }
                }
                done += work.len();
                let s = Instant::now();
                db.commit(work)?;
                db.poll_maintenance(Duration::from_millis(5))?;
                busy += s.elapsed().as_secs_f64();
            }
            println!(
                "{}",
                json!({"mode": "churn", "round": round, "step": step, "operations": count,
                    "seconds": busy, "disk_mb": disk(dir) / 1e6, "query_ms": probe(&db)?,
                    "memory": memory()})
            );
        }
        drop(db);
        db = open(dir, false)?;
        let t = Instant::now();
        db.maintain_idle()?;
        db.wait_for_derived_indexes()?;
        db.maintain_idle()?;
        let seconds = t.elapsed().as_secs_f64();
        let bad = live.verify(&db, 1)?;
        wrong += bad;
        let logical: usize = (0..live.0.len())
            .filter(|i| live.0[*i] != 0)
            .map(|i| live.doc(i).text.len())
            .sum();
        let (mut words, mut runs) = (0.0, 0);
        for f in std::fs::read_dir(dir)?.flatten() {
            let name = f.file_name().into_string().unwrap();
            if name.ends_with(".words.idx") || name.ends_with(".grams.idx") {
                words += f.metadata()?.len() as f64;
            }
            runs += u32::from(name.ends_with(".fdb"));
        }
        println!(
            "{}",
            json!({"mode": "churn", "round": round, "step": "maintained", "seconds": seconds,
                "disk_mb": disk(dir) / 1e6, "text_mb": logical as f64 / 1e6,
                "space_amplification": disk(dir) / logical as f64,
                "dictionaries_mb": words / 1e6, "source_files": runs,
                "write_amplification": (written() - w0) / text, "query_ms": probe(&db)?,
                "memory": memory(), "wrong_documents": bad})
        );
    }
    println!(
        "{}",
        json!({"mode": "churn", "documents": n, "rounds": rounds, "wrong": wrong,
            "status": if wrong == 0 { "PASS" } else { "FAIL" }})
    );
    Ok(())
}

struct Shared {
    stop: AtomicBool,
    errors: AtomicU64,
    mismatches: AtomicU64,
    times: Mutex<Vec<f64>>,
}
fn soak_reader(k: u64, reader: SnapshotReader, shared: &Shared) {
    let mut r = Rng::new(k, 88);
    let texts = [
        "rapor",
        "ist",
        "report error",
        "olduğu",
        "kitap",
        "yokboyle",
        "code=500",
    ];
    while !shared.stop.load(Ordering::Relaxed) {
        let mut q = Query::new("shared");
        q.text = texts[r.below(texts.len())].into();
        q.matching = [Match::Word, Match::Prefix, Match::Substring][r.below(3)];
        if r.below(3) == 0 {
            q.sort = Sort::field("mtime", SortOrder::Desc);
        }
        q.limit = 20;
        let t = Instant::now();
        let page = reader.acquire().and_then(|s| s.search(&q));
        shared.times.lock().unwrap().push(ms(t));
        match page {
            Err(e) => {
                eprintln!("{e} for {q:?}");
                shared.errors.fetch_add(1, Ordering::Relaxed);
            }
            Ok(p) => {
                // Every hit really holds the terms and comes once.
                let mut seen = BTreeSet::new();
                let wrong = p.hits.iter().any(|h| {
                    let d = h.document.as_ref().unwrap();
                    let text = crate::model::fold(&format!("{}\n{}", d.title, d.text));
                    !seen.insert(h.key.clone())
                        || !q
                            .text
                            .split(' ')
                            .all(|t| text.contains(&crate::model::fold(t)))
                });
                shared
                    .mismatches
                    .fetch_add(u64::from(wrong), Ordering::Relaxed);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Mixed work with a line of telemetry every 10 s and a full comparison at
/// the end.
/// `pace`: one commit starts every so many ms (0: 20 ms after the last), so
/// that two modes can be compared at the same write rate.
pub fn soak(dir: &str, n: usize, seconds: u64, grow: bool, writes: bool, pace: u64) -> Result<()> {
    let path = Path::new(dir);
    let _ = std::fs::remove_dir_all(path);
    let mut db = open(path, false)?;
    let room = if grow { n * 3 } else { n } + n / 5;
    let mut live = Live(vec![0; room]);
    for at in (0..n).step_by(1000) {
        let ids = at..(at + 1000).min(n);
        live.0[ids.clone()].fill(1);
        db.commit(ids.map(|i| put(live.doc(i))))?;
        db.poll_maintenance(Duration::from_millis(5))?;
    }
    db.maintain_idle()?;
    db.wait_for_derived_indexes()?;
    let reader = db.snapshot_reader()?;
    let shared = Shared {
        stop: AtomicBool::new(false),
        errors: AtomicU64::new(0),
        mismatches: AtomicU64::new(0),
        times: Mutex::new(vec![]),
    };
    let start = Instant::now();
    let mut work = || -> Result<bool> {
        let (mut told, mut operations, mut top) = (Instant::now(), 0u64, n);
        let mut commits = vec![];
        DiagnosticInfo::start_write_profile(&mut db, 1024)?;
        let mut r = Rng::new(6, 6);
        let mut next = Instant::now();
        while start.elapsed() < Duration::from_secs(seconds) {
            let mut batch = BTreeMap::new();
            for _ in 0..if writes { 1 + r.below(60) } else { 0 } {
                let id = if grow && r.below(3) == 0 && top < room {
                    top += 1;
                    top - 1
                } else {
                    r.below(if grow { top } else { room })
                };
                if batch.contains_key(&id) {
                    continue;
                }
                if live.0[id] != 0 && r.below(4) == 0 {
                    live.0[id] = 0;
                    batch.insert(id, delete(id));
                } else {
                    live.0[id] = 1 + r.below(60) as u32;
                    batch.insert(id, put(live.doc(id)));
                }
            }
            if !batch.is_empty() {
                operations += batch.len() as u64;
                let t = Instant::now();
                db.commit(batch.into_values())?;
                commits.push(ms(t));
            }
            db.poll_maintenance(Duration::from_millis(10))?;
            if pace == 0 {
                std::thread::sleep(Duration::from_millis(20));
            } else {
                next = (next + Duration::from_millis(pace)).max(Instant::now());
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            if told.elapsed() > Duration::from_secs(10) {
                let times = std::mem::take(&mut *shared.times.lock().unwrap());
                let took = told.elapsed().as_secs_f64();
                told = Instant::now();
                let bad = live.verify(&db, room / 200)?;
                shared.mismatches.fetch_add(bad, Ordering::Relaxed);
                let stats = db.stats()?;
                // Where the time of every long commit went.
                let trace = DiagnosticInfo::take_write_profile(&mut db);
                for f in trace.into_iter().flat_map(|t| t.frames) {
                    if f.elapsed_ns > 150_000_000 {
                        let ms = |ns: u64| ns / 1_000_000;
                        let phases = f.phases.iter().filter(|p| p.elapsed_ns > 5_000_000);
                        let phases: Vec<_> = phases.map(|p| (p.name, ms(p.elapsed_ns))).collect();
                        println!(
                            "{}",
                            json!({"long_commit_ms": ms(f.elapsed_ns),
                            "at": start.elapsed().as_secs(), "segments": stats.segments,
                            "phases": phases})
                        );
                    }
                }
                DiagnosticInfo::start_write_profile(&mut db, 1024)?;
                println!(
                    "{}",
                    json!({"t": start.elapsed().as_secs(), "memory": memory(), "cpu_s": cpu(),
                        "queries_per_s": times.len() as f64 / took, "search_ms": quantiles(times),
                        "commit_ms": quantiles(std::mem::take(&mut commits)),
                        "documents": stats.documents, "segments": stats.segments,
                        "dictionary_mb": stats.word_index_bytes as f64 / 1e6,
                        "disk_mb": disk(path) / 1e6, "operations": operations,
                        "errors": shared.errors.load(Ordering::Relaxed),
                        "mismatches": shared.mismatches.load(Ordering::Relaxed)})
                );
            }
        }
        Ok(db.check_now()?.is_sound())
    };
    let sound = std::thread::scope(|s| {
        for k in 0..3 {
            let (reader, shared) = (reader.clone(), &shared);
            s.spawn(move || soak_reader(k, reader, shared));
        }
        let result = work();
        shared.stop.store(true, Ordering::Relaxed);
        result
    })?;
    drop(reader);
    drop(db);
    let db = open(path, false)?;
    let wrong = live.verify(&db, 1)?;
    let errors = shared.errors.into_inner();
    let mismatches = shared.mismatches.into_inner();
    let pass = sound && wrong == 0 && errors == 0 && mismatches == 0;
    println!(
        "{}",
        json!({"mode": "soak", "light_wal": crate::light(), "documents": n, "seconds": seconds, "growing": grow, "pace_ms": pace,
            "writes": writes, "wrong_after_reopen": wrong, "errors": errors,
            "mismatches": mismatches, "full_check_sound": sound,
            "status": if pass { "PASS" } else { "FAIL" }})
    );
    Ok(())
}

/// One `merge_all` on a database written by `load`: its time, writes and
/// peaks. `busy`: with ticks beside a steady writer and a searching thread,
/// whose waits are compared with those of the seconds before. More `readers`
/// than one search without a pause, to leave the merge no idle core.
#[cfg(merge_all)]
pub fn merge(dir: &str, n: usize, readers: usize) -> Result<()> {
    let busy = readers > 0;
    let path = Path::new(dir);
    let mut db = open(path, false)?;
    let before = json!({"runs": db.stats()?.segments, "disk_mb": disk(path) / 1e6});
    let (stop, largest) = (AtomicBool::new(false), Mutex::new((0f64, 0f64)));
    let (searches, wrong) = (Mutex::new(vec![]), AtomicU64::new(0));
    let list = queries(n);
    let reader = db.snapshot_reader()?;
    let (mut quiet, mut during, mut w0) = (json!(null), json!(null), written());
    let mut seconds = 0.0;
    std::thread::scope(|s| -> Result<()> {
        s.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                let mut most = largest.lock().unwrap();
                most.0 = most.0.max(disk(path));
                most.1 = most.1.max(memory()["anon"].as_f64().unwrap_or(0.0));
                drop(most);
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        for k in 0..readers {
            let (stop, searches, wrong) = (&stop, &searches, &wrong);
            let (list, reader) = (&list, reader.clone());
            s.spawn(move || {
                let mut r = Rng::new(9 + k as u64, 9);
                while !stop.load(Ordering::Relaxed) {
                    let (_, term, count) = &list[r.below(list.len())];
                    let t = Instant::now();
                    let page = (reader.acquire()).and_then(|s| s.search(&query_of(term, How::Ten)));
                    searches.lock().unwrap().push(ms(t));
                    let right = page.is_ok_and(|p| p.hits.len() == (*count).min(10));
                    wrong.fetch_add(u64::from(!right), Ordering::Relaxed);
                    if readers == 1 {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
            });
        }
        let mut version = 9000;
        let mut r = Rng::new(3, 3);
        let mut write = |db: &mut Database, commits: &mut [Vec<f64>; 2]| -> Result<()> {
            version += 1;
            let at = n + r.below(n);
            let work: Vec<_> = (at..at + 50)
                .map(|id| put(document(id, version, 1000)))
                .collect();
            let t = Instant::now();
            db.commit(work)?;
            commits[0].push(ms(t));
            let t = Instant::now();
            db.poll_maintenance(Duration::from_millis(5))?;
            commits[1].push(ms(t));
            // Where the time of a long one went.
            let trace = DiagnosticInfo::take_write_profile(db);
            for f in trace.into_iter().flat_map(|t| t.frames) {
                if f.elapsed_ns > 100_000_000 {
                    let phases = f.phases.iter().filter(|p| p.elapsed_ns > 5_000_000);
                    let phases: Vec<_> =
                        phases.map(|p| (p.name, p.elapsed_ns / 1_000_000)).collect();
                    println!(
                        "{}",
                        json!({"long_ms": f.elapsed_ns / 1_000_000, "phases": phases})
                    );
                }
            }
            DiagnosticInfo::start_write_profile(db, 1024)?;
            std::thread::sleep(Duration::from_millis(20));
            Ok(())
        };
        let mut work = || -> Result<()> {
            if busy {
                let (t, mut commits) = (Instant::now(), [vec![], vec![]]);
                while t.elapsed() < Duration::from_secs(15) {
                    write(&mut db, &mut commits)?;
                }
                let found = std::mem::take(&mut *searches.lock().unwrap());
                quiet = json!({"commit_and_tick_ms": commits.map(quantiles), "search_ms": quantiles(found)});
            }
            reset_peak();
            w0 = written();
            let (t, mut commits) = (Instant::now(), [vec![], vec![]]);
            if busy {
                db.start_merge_all()?;
                while db.merge_all_running() {
                    write(&mut db, &mut commits)?;
                }
            } else {
                db.merge_all()?;
            }
            seconds = t.elapsed().as_secs_f64();
            let found = std::mem::take(&mut *searches.lock().unwrap());
            during = json!({"commit_and_tick_ms": commits.map(quantiles), "search_ms": quantiles(found)});
            Ok(())
        };
        let result = work();
        stop.store(true, Ordering::Relaxed);
        result
    })?;
    let bytes = written() - w0;
    let peak = memory();
    let (largest, anon) = largest.into_inner().unwrap();
    let runs = db.stats()?.segments;
    db.maintain_idle()?;
    db.wait_for_derived_indexes()?;
    let mut bad = wrong.into_inner();
    for (_, term, count) in &list {
        let total = db.search(&query_of(term, How::Count))?.total.count();
        bad += u64::from(total != *count);
    }
    let sound = db.check_now()?.is_sound();
    println!(
        "{}",
        json!({"mode": "merge", "documents": n, "busy": busy, "readers": readers, "before": before, "runs": runs,
            "seconds": seconds, "written_mb": bytes / 1e6, "disk_mb": disk(path) / 1e6,
            "largest_disk_seen_mb": largest / 1e6, "largest_anon_seen_mb": anon, "memory": peak,
            "without": quiet, "during": during, "wrong": bad, "full_check_sound": sound,
            "status": if bad == 0 && sound { "PASS" } else { "FAIL" }})
    );
    Ok(())
}
