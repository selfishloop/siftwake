#[allow(dead_code)]
#[path = "../../bench_support/churn.rs"]
mod churn;
mod sqlite_arm;
mod tantivy_arm;

use churn::{Case, Corpus, Result, Row, cpu_ms, emit, key, memory};
use serde_json::json;
use siftwake::{Database, Document, Guard, MatchTotal, Mutation, Options, Query, Snapshot};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
    rc::Rc,
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};
use tantivy::{IndexReader, Searcher};
use tantivy_arm::Fields;

const N: usize = 50_000;
const BATCH: usize = 500;
const FIRST_QUERY: &str = "olduğu";
const LIMIT: usize = 50;
const MAX_SLOT_BYTES: u64 = 1_500 * 1024 * 1024;

#[derive(PartialEq, Debug)]
struct Page {
    total: usize,
    hits: Vec<Document>,
}

/// Text matching of this run, from `BENCH_MATCH` (default: substring, the
/// earlier comparisons).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Matching {
    Substring,
    Word,
    Prefix,
}

pub fn matching() -> Matching {
    static MODE: OnceLock<Matching> = OnceLock::new();
    *MODE.get_or_init(|| match env::var("BENCH_MATCH").as_deref() {
        Err(_) | Ok("substring") => Matching::Substring,
        Ok("word") => Matching::Word,
        Ok("prefix") => Matching::Prefix,
        Ok(other) => panic!("unknown BENCH_MATCH {other}"),
    })
}

/// Large documents follow the 50k corpus: ids N, N+1, N+2.
const LARGE_TARGETS: [usize; 3] = [2 << 20, 8 << 20, (32 << 20) - (64 << 10)];

/// `BENCH_LARGE=1`: the large documents are committed; the oracle includes them.
fn large_present() -> bool {
    env::var_os("BENCH_LARGE").is_some()
}

#[derive(Clone, Copy, PartialEq)]
enum Arm {
    Fdb,
    /// Siftwake with `streamed_wal_layer` for every write after the seed.
    FdbLayer,
    Tantivy,
    /// SQLite FTS5 (word and prefix runs only).
    Sqlite,
}

impl Arm {
    fn name(self) -> &'static str {
        match self {
            Self::Fdb => "fdb",
            Self::FdbLayer => "fdb-layer",
            Self::Tantivy => "tantivy",
            Self::Sqlite => "sqlite",
        }
    }
    fn is_fdb(self) -> bool {
        matches!(self, Self::Fdb | Self::FdbLayer)
    }
}

fn open_db(arm: Arm, path: &Path) -> Result<Database> {
    Ok(Database::open_with_options(
        path,
        Options {
            streamed_wal_layer: arm == Arm::FdbLayer,
            ..Options::default()
        },
    )?)
}

enum ReadView {
    Fdb(Snapshot),
    Tantivy(Fields, Searcher),
    Sqlite(Rc<rusqlite::Connection>),
}

fn query(text: &str, offset: usize, limit: usize) -> Query {
    let mut query = Query::new("shared");
    query.collection = Some("texts".to_owned());
    query.text = text.to_owned();
    query.offset = offset;
    query.limit = limit;
    query.matching = match matching() {
        Matching::Substring => siftwake::Match::Substring,
        Matching::Word => siftwake::Match::Word,
        Matching::Prefix => siftwake::Match::Prefix,
    };
    query
}

impl ReadView {
    fn open(arm: Arm, path: &Path) -> Result<(Self, Option<Database>)> {
        match arm {
            Arm::Fdb | Arm::FdbLayer => {
                let mut db = Database::open(path)?;
                let view = db.snapshot_reader()?.acquire()?;
                Ok((Self::Fdb(view), Some(db)))
            }
            Arm::Tantivy => {
                let (_, fields, reader) = tantivy_arm::open_index(path)?;
                Ok((Self::Tantivy(fields, reader.searcher()), None))
            }
            Arm::Sqlite => Ok((Self::Sqlite(Rc::new(sqlite_arm::connect(path)?)), None)),
        }
    }

    fn search(&self, text: &str, offset: usize, limit: usize, capped: bool) -> Result<Page> {
        match self {
            Self::Fdb(view) => {
                let mut query = query(text, offset, limit);
                let (total, hits) = if capped {
                    let page = view.search(&query)?;
                    let total = match page.total {
                        MatchTotal::Exact(n) | MatchTotal::AtLeast(n) => n.min(offset + limit),
                    };
                    (total, page.hits)
                } else {
                    query.count = siftwake::Count::Exact;
                    let page = view.search(&query)?;
                    (page.total.count(), page.hits)
                };
                Ok(Page {
                    total,
                    hits: hits.into_iter().filter_map(|hit| hit.document).collect(),
                })
            }
            Self::Tantivy(fields, searcher) => {
                tantivy_arm::search(searcher, *fields, text, offset, limit, capped)
            }
            Self::Sqlite(db) => sqlite_arm::search_with(db, text, offset, limit, capped, true),
        }
    }

    /// One probe call: (total, hits). `full == false` returns keys only.
    fn probe_search(
        &self,
        text: &str,
        limit: usize,
        capped: bool,
        full: bool,
    ) -> Result<(usize, usize)> {
        match self {
            Self::Fdb(view) => {
                let mut query = query(text, 0, limit);
                if !capped {
                    query.count = siftwake::Count::Exact;
                }
                if !full {
                    query.hits = siftwake::Hits::Keys;
                }
                let page = view.search(&query)?;
                let total = match page.total {
                    MatchTotal::Exact(n) | MatchTotal::AtLeast(n) => n,
                };
                let total = if capped { total.min(limit) } else { total };
                Ok((total, page.hits.len()))
            }
            Self::Tantivy(fields, searcher) => {
                let page =
                    tantivy_arm::search_with(searcher, *fields, text, 0, limit, capped, full)?;
                Ok((page.total, page.hits.len()))
            }
            Self::Sqlite(db) => {
                let page = sqlite_arm::search_with(db, text, 0, limit, capped, full)?;
                Ok((page.total, page.hits.len()))
            }
        }
    }

    fn segments(&self) -> Option<usize> {
        match self {
            Self::Fdb(_) | Self::Sqlite(_) => None,
            Self::Tantivy(_, searcher) => Some(searcher.segment_readers().len()),
        }
    }
}

fn corpus() -> Result<Corpus> {
    let corpus = Corpus::open()?;
    assert_eq!(corpus.index.entries.len(), N);
    assert_eq!(corpus.index.cases.len(), 41);
    assert_eq!(corpus.index.cases[0].text, FIRST_QUERY);
    Ok(corpus)
}

fn original(corpus: &mut Corpus, id: usize) -> Result<Document> {
    corpus.document(
        id,
        &Row {
            body: id,
            revision: 0,
            version: 0,
        },
    )
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn size(path: &Path) -> Result<u64> {
    let mut bytes = 0;
    for file in fs::read_dir(path)? {
        let file = file?;
        let info = file.metadata()?;
        assert!(info.is_file(), "unexpected subdirectory");
        bytes += info.len();
    }
    assert!(bytes <= MAX_SLOT_BYTES, "benchmark slot exceeded 1500 MiB");
    Ok(bytes)
}

fn seed(arm: Arm, path: &Path) -> Result<()> {
    assert!(
        path.is_dir() && fs::read_dir(path)?.next().is_none(),
        "seed needs an empty owned slot"
    );
    let mut corpus = corpus()?;
    let mut commits = Vec::new();
    let cpu = cpu_ms().unwrap();
    let start = Instant::now();
    let mut derived_ms = 0.0;
    let (write_ms, segments) = match arm {
        Arm::Fdb | Arm::FdbLayer => {
            let mut db = Database::open(path)?;
            for first in (0..N).step_by(BATCH) {
                let at = Instant::now();
                db.commit((first..first + BATCH).map(|id| {
                    original(&mut corpus, id)
                        .map(|document| Mutation::Put {
                            document,
                            guard: Guard::Missing,
                        })
                        .map_err(|e| siftwake::Error::Invalid(e.to_string()))
                }))?;
                commits.push(ms(at));
                if first % 5000 == 0 {
                    size(path)?;
                }
            }
            let write_ms = ms(start);
            let stats = db.maintain_idle()?;
            assert_eq!(stats.documents, N);
            // The default profile builds the word dictionary and mtime order
            // in the background after maintain_idle; maintenance ends when
            // they are on disk.
            let derived = Instant::now();
            db.wait_for_derived_indexes()?;
            derived_ms = ms(derived);
            (write_ms, stats.segments)
        }
        Arm::Tantivy => {
            let (index, fields) = tantivy_arm::create(path, matching())?;
            let mut writer = index.writer_with_num_threads(1, tantivy_arm::WRITER_BYTES)?;
            for first in (0..N).step_by(BATCH) {
                let at = Instant::now();
                for id in first..first + BATCH {
                    let input = tantivy_arm::encode(fields, id, original(&mut corpus, id)?)?;
                    if let Err(error) = writer.add_document(input) {
                        let worker = writer.prepare_commit().err();
                        return Err(
                            format!("Tantivy add at key {id}: {error}; worker {worker:?}").into(),
                        );
                    }
                }
                writer.commit()?;
                commits.push(ms(at));
                if first % 5000 == 0 {
                    size(path)?;
                }
            }
            let write_ms = ms(start);
            writer.wait_merging_threads()?;
            (write_ms, index.searchable_segment_ids()?.len())
        }
        Arm::Sqlite => {
            let mut db = sqlite_arm::create(path)?;
            for first in (0..N).step_by(BATCH) {
                let at = Instant::now();
                let tx = db.transaction()?;
                for id in first..first + BATCH {
                    sqlite_arm::insert(&tx, id, &original(&mut corpus, id)?)?;
                }
                tx.commit()?;
                commits.push(ms(at));
                if first % 5000 == 0 {
                    size(path)?;
                }
            }
            let write_ms = ms(start);
            sqlite_arm::maintain(&db)?;
            assert_eq!(sqlite_arm::count(&db)?, N);
            (write_ms, 0)
        }
    };
    emit(
        json!({"mode":"seed","arm":arm.name(),"documents":N,"segments":segments,
        "recodes":format!("{:?}", siftwake::diag::payload_recodes()),
        "write_ms":write_ms,"derived_ms":derived_ms,"total_ms":ms(start),"cpu_ms":cpu_ms().unwrap()-cpu,
        "commits_ms":commits,"bytes":size(path)?,"memory":memory()}),
    );
    Ok(())
}

fn checked(arm: Arm, path: &Path) -> Result<()> {
    let mut corpus = corpus()?;
    match arm {
        Arm::Fdb | Arm::FdbLayer => {
            let db = Database::open(path)?;
            let stats = db.stats()?;
            assert_eq!(stats.documents, N);
            assert_eq!(stats.sequence, (N / BATCH) as u64);
            for id in 0..N {
                let actual = db.get(&key(id))?.ok_or("missing FDB doc")?;
                assert_eq!(actual.version, (id / BATCH + 1) as u64);
                assert!(
                    actual.document == original(&mut corpus, id)?,
                    "unexpected FDB payload {id}"
                );
            }
        }
        Arm::Tantivy => {
            let (index, fields, reader) = tantivy_arm::open_index(path)?;
            assert!(index.validate_checksum()?.is_empty());
            let searcher = reader.searcher();
            assert_eq!(searcher.num_docs(), N as u64);
            tantivy_arm::verify_all(&searcher, fields, |id| original(&mut corpus, id))?;
        }
        Arm::Sqlite => {
            let db = sqlite_arm::connect(path)?;
            sqlite_arm::verify_all(&db, |id| original(&mut corpus, id))?;
        }
    }
    emit(json!({"mode":"verify_all","arm":arm.name(),"documents":N,"oracle":true}));
    Ok(())
}

/// Bodies joined into large document `i`, from the catalog's text lengths.
fn large_range(corpus: &Corpus, i: usize) -> std::ops::Range<usize> {
    let mut start = 0;
    let mut out = 0..0;
    for target in &LARGE_TARGETS[..=i] {
        let mut end = start;
        let mut bytes = 0;
        while bytes + corpus.index.entries[end].text_bytes < *target {
            bytes += corpus.index.entries[end].text_bytes + 1;
            end += 1;
        }
        out = start..end;
        start = end;
    }
    out
}

fn large_document(corpus: &mut Corpus, i: usize) -> Result<Document> {
    let mut text = String::with_capacity(LARGE_TARGETS[i]);
    for body in large_range(corpus, i) {
        let doc = original(corpus, body)?;
        assert_eq!(doc.text.len(), corpus.index.entries[body].text_bytes);
        text.push_str(&doc.text);
        text.push('\n');
    }
    assert!(text.len() <= LARGE_TARGETS[i]);
    Ok(Document {
        key: key(N + i),
        title: format!("large {i}"),
        text,
        fields: BTreeMap::new(),
        links: vec![],
    })
}

fn document(corpus: &mut Corpus, id: usize) -> Result<Document> {
    if id < N {
        original(corpus, id)
    } else {
        large_document(corpus, id - N)
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
}

/// Matching ids per case base, from an independent scan of the corpus.
/// Substring uses the catalog mask; word and prefix read every document once
/// and cache the result in `BENCH_ORACLE`.
fn oracle(corpus: &mut Corpus) -> Result<&'static Vec<Vec<usize>>> {
    static ORACLE: OnceLock<Vec<Vec<usize>>> = OnceLock::new();
    if let Some(o) = ORACLE.get() {
        return Ok(o);
    }
    let cases = corpus.index.cases.clone();
    let bases = cases.iter().map(|c| c.base).max().unwrap() + 1;
    let mut texts = vec![String::new(); bases];
    for case in &cases {
        texts[case.base] = case.text.clone();
    }
    let mut ids: Vec<Vec<usize>> = match matching() {
        Matching::Substring => (0..bases)
            .map(|base| {
                corpus
                    .index
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| row.mask & (1 << base) != 0)
                    .map(|(id, _)| id)
                    .collect()
            })
            .collect(),
        mode => {
            let cache = env::var("BENCH_ORACLE").map_err(|_| "BENCH_ORACLE is required")?;
            if let Ok(bytes) = fs::read(&cache) {
                serde_json::from_slice(&bytes)?
            } else {
                let terms: Vec<Vec<String>> = texts
                    .iter()
                    .map(|t| t.split_whitespace().map(churn::fold).collect())
                    .collect();
                let mut out = vec![Vec::new(); bases];
                for id in 0..N {
                    let doc = original(corpus, id)?;
                    let folded = [churn::fold(&doc.title), churn::fold(&doc.text)];
                    let set: BTreeSet<&str> = folded.iter().flat_map(|t| words(t)).collect();
                    for (base, terms) in terms.iter().enumerate() {
                        let hit = terms.iter().all(|term| match mode {
                            Matching::Word => set.contains(term.as_str()),
                            _ => set
                                .range(term.as_str()..)
                                .next()
                                .is_some_and(|w| w.starts_with(term.as_str())),
                        });
                        if hit {
                            out[base].push(id);
                        }
                    }
                }
                fs::write(&cache, serde_json::to_vec(&out)?)?;
                out
            }
        }
    };
    if large_present() {
        // Each term may come from a different joined body, so check the
        // large document's own words.
        for i in 0..LARGE_TARGETS.len() {
            let doc = large_document(corpus, i)?;
            let folded = [churn::fold(&doc.title), churn::fold(&doc.text)];
            let set: BTreeSet<&str> = folded.iter().flat_map(|t| words(t)).collect();
            for (base, list) in ids.iter_mut().enumerate() {
                let hit =
                    texts[base]
                        .split_whitespace()
                        .map(churn::fold)
                        .all(|term| match matching() {
                            Matching::Word => set.contains(term.as_str()),
                            Matching::Prefix => set
                                .range(term.as_str()..)
                                .next()
                                .is_some_and(|w| w.starts_with(term.as_str())),
                            Matching::Substring => folded.iter().any(|t| t.contains(&term)),
                        });
                if hit {
                    list.push(N + i);
                }
            }
        }
    }
    Ok(ORACLE.get_or_init(|| ids))
}

fn expected(corpus: &mut Corpus, case: &Case, capped: bool) -> Result<Page> {
    let (offset, limit) = if capped {
        (0, LIMIT)
    } else {
        (case.offset, case.limit)
    };
    let ids = oracle(corpus)?[case.base].clone();
    let hits = ids
        .iter()
        .skip(offset)
        .take(limit)
        .map(|id| document(corpus, *id))
        .collect::<Result<_>>()?;
    Ok(Page {
        total: if capped {
            ids.len().min(LIMIT)
        } else {
            ids.len()
        },
        hits,
    })
}

fn open_probe(arm: Arm, path: &Path) -> Result<()> {
    let cpu = cpu_ms().unwrap();
    let start = Instant::now();
    let (reader, _db) = ReadView::open(arm, path)?;
    let open_ms = ms(start);
    let page = reader.search(FIRST_QUERY, 0, LIMIT, true)?;
    let first_ms = ms(start);
    let cpu_ms = cpu_ms().unwrap() - cpu;
    let rss = memory();
    let mut corpus = corpus()?;
    let case = corpus.index.cases[0].clone();
    let expected = expected(&mut corpus, &case, true)?;
    assert!(page == expected, "opening probe mismatch");
    emit(
        json!({"mode":"open","arm":arm.name(),"open_ms":open_ms,"first_ms":first_ms,
        "cpu_ms":cpu_ms,"memory":rss,"hits":page.hits.len(),"segments":reader.segments()}),
    );
    Ok(())
}

fn idle(arm: Arm, path: &Path) -> Result<()> {
    let (reader, _db) = ReadView::open(arm, path)?;
    thread::sleep(Duration::from_secs(2));
    emit(json!({"mode":"idle","arm":arm.name(),"memory":memory(),"segments":reader.segments()}));
    drop(reader);
    Ok(())
}

fn matrix(arm: Arm, path: &Path, block: usize, samples: usize) -> Result<()> {
    let (reader, _db) = ReadView::open(arm, path)?;
    if let ReadView::Sqlite(db) = &reader {
        emit(json!({"mode":"plan","arm":arm.name(),"plan":sqlite_arm::plan(db)?}));
    }
    let mut corpus = corpus()?;
    let cases = corpus.index.cases.clone();
    let mut oracle = Vec::new();
    for capped in [false, true] {
        oracle.push(
            cases
                .iter()
                .map(|case| expected(&mut corpus, case, capped))
                .collect::<Result<Vec<_>>>()?,
        );
    }
    for case_id in 0..cases.len() {
        for capped in [false, true] {
            let case = &cases[case_id];
            let (offset, limit) = if capped {
                (0, LIMIT)
            } else {
                (case.offset, case.limit)
            };
            let got = reader.search(&case.text, offset, limit, capped)?;
            let want = &oracle[capped as usize][case_id];
            if got != *want {
                let keys = |p: &Page| p.hits.iter().map(|d| d.key.id.clone()).collect::<Vec<_>>();
                let (g, w) = (keys(&got), keys(want));
                let first = g.iter().zip(&w).position(|(a, b)| a != b);
                panic!(
                    "warmup oracle {} {capped}: total {} vs {}, hits {} vs {}, first differing hit {:?}: {:?} vs {:?}",
                    case.text,
                    got.total,
                    want.total,
                    g.len(),
                    w.len(),
                    first,
                    first.map(|i| &g[i]),
                    first.map(|i| &w[i])
                );
            }
        }
    }
    for round in 0..samples {
        let mut calls = Vec::with_capacity(cases.len() * 2);
        let cpu_start = cpu_ms().unwrap();
        let round_started = Instant::now();
        for n in 0..cases.len() {
            let case_id = (n * 17 + round * 13 + block * 19) % cases.len();
            let case = &cases[case_id];
            let capped_first = (round + block).is_multiple_of(2);
            for capped in [capped_first, !capped_first] {
                let (offset, limit) = if capped {
                    (0, LIMIT)
                } else {
                    (case.offset, case.limit)
                };
                let start = Instant::now();
                let page = reader.search(&case.text, offset, limit, capped)?;
                let latency = ms(start);
                assert!(
                    page == oracle[capped as usize][case_id],
                    "sample oracle {} {capped}",
                    case.text
                );
                calls.push(
                    json!({"case":case_id,"text":case.text,"offset":offset,"limit":limit,
                    "capped":capped,"ms":latency,"total":page.total,"hits":page.hits.len()}),
                );
            }
        }
        emit(
            json!({"mode":"matrix","arm":arm.name(),"block":block,"round":round,
            "wall_ms":ms(round_started),"cpu_ms":cpu_ms().unwrap()-cpu_start,"calls":calls}),
        );
    }
    // After every sample: the process (harness corpus and oracle included).
    // Working set counts mapped file pages; private commit does not.
    emit(json!({"mode":"matrix-memory","arm":arm.name(),"block":block,"memory":memory()}));
    Ok(())
}

// One writer lives on the stack per visibility run.
#[allow(clippy::large_enum_variant)]
enum Writer {
    Fdb(Database, siftwake::SnapshotReader),
    Tantivy(Fields, IndexReader, tantivy::IndexWriter),
    /// Writer connection and a shared reader connection (autocommit, so each
    /// statement sees the latest commit).
    Sqlite(
        rusqlite::Connection,
        Rc<rusqlite::Connection>,
        std::path::PathBuf,
    ),
}

impl Writer {
    fn open(arm: Arm, path: &Path) -> Result<Self> {
        match arm {
            Arm::Fdb | Arm::FdbLayer => {
                let mut db = open_db(arm, path)?;
                let reader = db.snapshot_reader()?;
                Ok(Self::Fdb(db, reader))
            }
            Arm::Tantivy => {
                let (index, fields, reader) = tantivy_arm::open_index(path)?;
                let writer = index.writer_with_num_threads(1, tantivy_arm::WRITER_BYTES)?;
                Ok(Self::Tantivy(fields, reader, writer))
            }
            Arm::Sqlite => Ok(Self::Sqlite(
                sqlite_arm::connect(path)?,
                Rc::new(sqlite_arm::connect(path)?),
                path.to_owned(),
            )),
        }
    }

    /// A view that keeps its state while later commits land. Siftwake and
    /// Tantivy views are snapshots; SQLite needs an open read transaction on
    /// its own connection.
    fn snapshot(&self) -> Result<ReadView> {
        match self {
            Self::Sqlite(_, _, path) => {
                let db = sqlite_arm::connect(path)?;
                db.execute_batch("BEGIN")?;
                Ok(ReadView::Sqlite(Rc::new(db)))
            }
            _ => self.view(),
        }
    }

    fn view(&self) -> Result<ReadView> {
        match self {
            Self::Fdb(_, reader) => Ok(ReadView::Fdb(reader.acquire()?)),
            Self::Tantivy(fields, reader, _) => Ok(ReadView::Tantivy(*fields, reader.searcher())),
            Self::Sqlite(_, reader, _) => Ok(ReadView::Sqlite(reader.clone())),
        }
    }

    fn insert(&mut self, id: usize, document: Document) -> Result<()> {
        match self {
            Self::Fdb(db, _) => {
                db.commit(std::iter::once(Ok(Mutation::Put {
                    document,
                    guard: Guard::Missing,
                })))?;
            }
            Self::Tantivy(fields, _, writer) => {
                writer.add_document(tantivy_arm::encode(*fields, id, document)?)?;
                writer.commit()?;
            }
            Self::Sqlite(db, _, _) => {
                let tx = db.transaction()?;
                sqlite_arm::insert(&tx, id, &document)?;
                tx.commit()?;
            }
        }
        Ok(())
    }

    fn replace(&mut self, id: usize, document: Document, version: u64) -> Result<()> {
        match self {
            Self::Fdb(db, _) => {
                db.commit(std::iter::once(Ok(Mutation::Put {
                    document,
                    guard: Guard::Version { version },
                })))?;
            }
            Self::Tantivy(fields, _, writer) => {
                writer.delete_term(tantivy_arm::id_term(*fields, id));
                writer.add_document(tantivy_arm::encode(*fields, id, document)?)?;
                writer.commit()?;
            }
            Self::Sqlite(db, _, _) => {
                let tx = db.transaction()?;
                sqlite_arm::replace(&tx, id, &document)?;
                tx.commit()?;
            }
        }
        Ok(())
    }

    fn publish(&self) -> Result<()> {
        if let Self::Tantivy(_, reader, _) = self {
            reader.reload()?;
        }
        Ok(())
    }

    fn finish(self) -> Result<()> {
        if let Self::Tantivy(_, _, writer) = self {
            writer.wait_merging_threads()?;
        }
        Ok(())
    }
}

fn visibility(arm: Arm, path: &Path, start_at: usize) -> Result<()> {
    let mut corpus = corpus()?;
    let selections: Vec<_> = [
        (2_048, 4_096),
        (4_096, 16_384),
        (16_384, 65_536),
        (65_536, 200_000),
    ]
    .into_iter()
    .flat_map(|(low, high)| {
        corpus
            .index
            .entries
            .iter()
            .enumerate()
            .filter(move |(_, entry)| (low..high).contains(&entry.text_bytes))
            .take(6)
            .map(|(id, _)| id)
    })
    .collect();
    assert_eq!(selections.len(), 24);
    let mut writer = Writer::open(arm, path)?;
    for (i, id) in selections.into_iter().enumerate().skip(start_at) {
        let marker = format!("fzdbtantivyvisibilityq{id:010}k");
        let mut document = original(&mut corpus, id)?;
        document.text.push(' ');
        document.text.push_str(&marker);
        let initial = if i == 0 {
            writer.snapshot()?
        } else {
            writer.view()?
        };
        let before = initial.search(&marker, 0, LIMIT, true)?;
        if before.total != 0 {
            assert!(arm == Arm::Tantivy && start_at != 0 && i == start_at);
            assert_eq!(before.total, 1);
            assert!(before.hits == [document]);
            emit(
                json!({"mode":"visibility_recovered","arm":arm.name(),"sample":i,"id":id,
                "outcome":"already visible on reopen; no complete latency sample"}),
            );
            continue;
        }
        let old = if i == 0 {
            Some(initial)
        } else {
            drop(initial);
            None
        };
        let bytes = document.text.len();
        let mutation = document.clone();
        let start = Instant::now();
        writer.replace(id, mutation, (id / BATCH + 1) as u64)?;
        let commit_ms = ms(start);
        writer.publish()?;
        let ready_ms = ms(start);
        let page = writer.view()?.search(&marker, 0, LIMIT, true)?;
        let visible_ms = ms(start);
        assert_eq!(page.total, 1);
        assert!(page.hits == [document]);
        if let Some(old) = old {
            assert_eq!(old.search(&marker, 0, LIMIT, true)?.total, 0);
        }
        emit(
            json!({"mode":"visibility","arm":arm.name(),"sample":i,"id":id,"text_bytes":bytes,
            "commit_ms":commit_ms,"ready_ms":ready_ms,"visible_ms":visible_ms}),
        );
    }
    writer.finish()?;
    Ok(())
}

/// Commit large document `i` in its own process. Memory: after the document
/// is built (the caller's copy) and after the commit (OS lifetime peak).
fn large(arm: Arm, path: &Path, i: usize) -> Result<()> {
    let mut corpus = corpus()?;
    let bytes_before = size(path)?;
    let document = large_document(&mut corpus, i)?;
    let text_bytes = document.text.len();
    let built = memory();
    let mut writer = Writer::open(arm, path)?;
    let opened = memory();
    let start = Instant::now();
    writer.insert(N + i, document)?;
    let commit_ms = ms(start);
    let committed = memory();
    writer.publish()?;
    let finish = Instant::now();
    writer.finish()?;
    let finish_ms = ms(finish);
    emit(
        json!({"mode":"large","arm":arm.name(),"doc":i,"text_bytes":text_bytes,
        "commit_ms":commit_ms,"finish_ms":finish_ms,"memory_built":built,"memory_opened":opened,
        "memory_committed":committed,"memory":memory(),
        "bytes_before":bytes_before,"bytes_after":size(path)?}),
    );
    Ok(())
}

/// Maintenance after the large documents: Siftwake merge, publish and derived
/// caches; Tantivy merges.
fn large_maintain(arm: Arm, path: &Path) -> Result<()> {
    let bytes_before = size(path)?;
    let start = Instant::now();
    let segments = if arm.is_fdb() {
        let mut db = open_db(arm, path)?;
        let stats = db.maintain_idle()?;
        db.wait_for_derived_indexes()?;
        assert_eq!(stats.documents, N + LARGE_TARGETS.len());
        stats.segments
    } else if arm == Arm::Sqlite {
        let db = sqlite_arm::connect(path)?;
        sqlite_arm::maintain(&db)?;
        assert_eq!(sqlite_arm::count(&db)?, N + LARGE_TARGETS.len());
        0
    } else {
        let (index, _, _) = tantivy_arm::open_index(path)?;
        let writer: tantivy::IndexWriter =
            index.writer_with_num_threads(1, tantivy_arm::WRITER_BYTES)?;
        writer.wait_merging_threads()?;
        index.searchable_segment_ids()?.len()
    };
    emit(
        json!({"mode":"large_maintain","arm":arm.name(),"ms":ms(start),"segments":segments,
        "bytes_before":bytes_before,"bytes_after":size(path)?,"memory":memory()}),
    );
    Ok(())
}

/// Stage breakdown by variation: for each probe query, first page or exact
/// count, full documents or keys only, page size 1 or 50. `reps` calls per
/// variant after one warm-up; medians and p95 are computed by the reader.
fn probe(arm: Arm, path: &Path, reps: usize) -> Result<()> {
    const TEXTS: [&str; 10] = [
        "büyük",
        "olduğu",
        "sanat",
        "joseph",
        "furlong",
        "kısım dişli",
        "ilçesine köyleri",
        "kendisine çıkacağını",
        "ve",
        "id",
    ];
    let (reader, db) = ReadView::open(arm, path)?;
    let runs = match &db {
        Some(db) => db.stats()?.segments,
        None => reader.segments().unwrap_or(0),
    };
    for text in TEXTS {
        for capped in [true, false] {
            for full in [true, false] {
                for limit in [1, LIMIT] {
                    let first = reader.probe_search(text, limit, capped, full)?;
                    let mut ms_all = Vec::with_capacity(reps);
                    for _ in 0..reps {
                        let start = Instant::now();
                        let got = reader.probe_search(text, limit, capped, full)?;
                        ms_all.push(ms(start));
                        assert_eq!(got, first);
                    }
                    emit(
                        json!({"mode":"probe","arm":arm.name(),"runs":runs,"text":text,
                        "capped":capped,"full":full,"limit":limit,"total":first.0,"hits":first.1,
                        "ms":ms_all}),
                    );
                }
            }
        }
    }
    Ok(())
}

/// Repeat bounded merges until the run count stops falling.
fn merge_all(path: &Path) -> Result<()> {
    use siftwake::diag::DiagnosticMaintenance;
    let mut db = Database::open(path)?;
    let mut runs = vec![db.stats()?.segments];
    for _ in 0..32 {
        db.compact()?;
        db.wait_for_compaction()?;
        db.maintain_idle()?;
        let n = db.stats()?.segments;
        runs.push(n);
        if n >= runs[runs.len() - 2] && runs.len() > 3 {
            break;
        }
    }
    db.wait_for_derived_indexes()?;
    emit(json!({"mode":"merge_all","runs":runs}));
    Ok(())
}

/// Compression probe: each document's JSON payload compressed alone, or in
/// blocks of 4, 16 and 64 KiB, with LZ4 (lz4_flex). Reports bytes, compress
/// time, and the time to read one document and a 50-document page.
fn compress_probe() -> Result<()> {
    let mut corpus = corpus()?;
    let mut docs = Vec::with_capacity(N);
    for id in 0..N {
        docs.push(serde_json::to_vec(&original(&mut corpus, id)?)?);
    }
    let raw: usize = docs.iter().map(Vec::len).sum();
    // 50-document pages: ascending ids from a spread of starting points.
    let pages: Vec<Vec<usize>> = (0..200)
        .map(|p| (0..50).map(|i| (p * 241 + i * 7) % N).collect())
        .collect();
    // Per document.
    let start = Instant::now();
    let single: Vec<Vec<u8>> = docs
        .iter()
        .map(|d| lz4_flex::block::compress_prepend_size(d))
        .collect();
    let compress_ms = ms(start);
    let packed: usize = single.iter().map(Vec::len).sum();
    let start = Instant::now();
    let mut check = 0usize;
    for page in &pages {
        for &id in page {
            check += lz4_flex::block::decompress_size_prepended(&single[id])
                .unwrap()
                .len();
        }
    }
    let page_ms = ms(start) / pages.len() as f64;
    emit(
        json!({"mode":"compress","layout":"document","raw":raw,"packed":packed,"ratio":raw as f64/packed as f64,"compress_ms":compress_ms,"page50_ms":page_ms,"check":check}),
    );
    for block in [4 << 10, 16 << 10, 64 << 10] {
        // Documents fill a block until it reaches the size; a larger
        // document is a block of its own.
        let mut blocks: Vec<Vec<u8>> = Vec::new();
        let mut place = vec![(0usize, 0usize, 0usize); N];
        let mut current: Vec<u8> = Vec::new();
        let mut members: Vec<usize> = Vec::new();
        let start = Instant::now();
        let flush = |current: &mut Vec<u8>,
                     members: &mut Vec<usize>,
                     blocks: &mut Vec<Vec<u8>>,
                     place: &mut Vec<(usize, usize, usize)>| {
            if current.is_empty() {
                return;
            }
            let b = blocks.len();
            for m in members.iter() {
                place[*m].0 = b;
            }
            blocks.push(lz4_flex::block::compress_prepend_size(current));
            current.clear();
            members.clear();
        };
        for (id, d) in docs.iter().enumerate() {
            place[id] = (0, current.len(), d.len());
            current.extend_from_slice(d);
            members.push(id);
            if current.len() >= block {
                flush(&mut current, &mut members, &mut blocks, &mut place);
            }
        }
        flush(&mut current, &mut members, &mut blocks, &mut place);
        let compress_ms = ms(start);
        let packed: usize = blocks.iter().map(Vec::len).sum();
        let start = Instant::now();
        let mut check = 0usize;
        for page in &pages {
            for &id in page {
                let (b, at, len) = place[id];
                let bytes = lz4_flex::block::decompress_size_prepended(&blocks[b]).unwrap();
                check += bytes[at..at + len].len();
            }
        }
        let page_ms = ms(start) / pages.len() as f64;
        emit(
            json!({"mode":"compress","layout":format!("block{}k", block >> 10),"raw":raw,"packed":packed,"ratio":raw as f64/packed as f64,"compress_ms":compress_ms,"page50_ms":page_ms,"blocks":blocks.len(),"check":check}),
        );
    }
    // Uncompressed: copying the same documents.
    let start = Instant::now();
    let mut check = 0usize;
    for page in &pages {
        for &id in page {
            check += docs[id].to_vec().len();
        }
    }
    emit(
        json!({"mode":"compress","layout":"none","raw":raw,"packed":raw,"ratio":1.0,"compress_ms":0.0,"page50_ms":ms(start) / pages.len() as f64,"check":check}),
    );
    Ok(())
}

/// Disk probe (13 Dec): stored fields per name, an OFF1-like body size, and
/// per-document LZ4 with a shared dictionary (64 KiB window) against plain
/// per-document LZ4. Reads the corpus only; writes nothing.
fn disk_probe() -> Result<()> {
    use std::collections::{BTreeMap, HashMap, HashSet};
    let mut corpus = corpus()?;
    let mut docs = Vec::with_capacity(N);
    let mut fields: BTreeMap<String, (usize, HashSet<String>, usize)> = BTreeMap::new();
    let (mut key_bytes, mut links, mut titles, mut texts, mut field_json) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    for id in 0..N {
        let d = original(&mut corpus, id)?;
        key_bytes += d.key.scope.len() + d.key.collection.len() + d.key.id.len();
        links += d.links.len();
        titles += d.title.len();
        texts += d.text.len();
        for (name, value) in &d.fields {
            let v = value.to_string();
            let e = fields.entry(name.clone()).or_default();
            e.0 += 1;
            e.2 += v.len();
            e.1.insert(v);
        }
        let f = serde_json::to_vec(&d.fields)?;
        field_json += f.len();
        // OFF1-like: 44-byte head, key strings, title, text, fields.
        let mut b = Vec::with_capacity(44 + d.title.len() + d.text.len() + f.len() + 40);
        b.extend_from_slice(&(id as u64).to_le_bytes());
        for len in [
            d.key.scope.len(),
            d.key.collection.len(),
            d.key.id.len(),
            d.title.len(),
            d.text.len(),
            f.len(),
            d.links.len(),
            0,
            0,
        ] {
            b.extend_from_slice(&(len as u32).to_le_bytes());
        }
        b.extend_from_slice(d.key.scope.as_bytes());
        b.extend_from_slice(d.key.collection.as_bytes());
        b.extend_from_slice(d.key.id.as_bytes());
        b.extend_from_slice(d.title.as_bytes());
        b.extend_from_slice(d.text.as_bytes());
        b.extend_from_slice(&f);
        docs.push(b);
    }
    for (name, (docs_with, distinct, bytes)) in &fields {
        emit(
            json!({"mode":"disk-probe","part":"field","name":name,"documents":docs_with,"distinct":distinct.len(),"value_bytes":bytes}),
        );
    }
    let raw: usize = docs.iter().map(Vec::len).sum();
    emit(
        json!({"mode":"disk-probe","part":"documents","documents":N,"raw":raw,"key_bytes":key_bytes,"title_bytes":titles,"text_bytes":texts,"field_json_bytes":field_json,"links":links}),
    );
    let pages: Vec<Vec<usize>> = (0..200)
        .map(|p| (0..50).map(|i| (p * 241 + i * 7) % N).collect())
        .collect();
    // Frequent word-start shingles of `len` bytes from the sample, packed
    // up to `size`; the most frequent last (nearest the document).
    let shingles = |sample: &[usize], len: usize, size: usize| -> Vec<u8> {
        let mut counts: HashMap<&[u8], u32> = HashMap::new();
        for &id in sample {
            let d = &docs[id][44..];
            for at in 0..d.len().saturating_sub(len) {
                if at == 0 || d[at - 1] == b' ' {
                    *counts.entry(&d[at..at + len]).or_default() += 1;
                }
            }
        }
        let mut v: Vec<(&[u8], u32)> = counts.into_iter().filter(|e| e.1 > 1).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let mut picked = Vec::new();
        let mut total = 0;
        for (s, _) in v {
            if total + s.len() > size {
                break;
            }
            total += s.len();
            picked.push(s);
        }
        picked.reverse();
        picked.concat()
    };
    let spread: Vec<usize> = (0..2000).map(|i| i * (N / 2000)).collect();
    let head: Vec<usize> = (0..2000).collect();
    let mut variants: Vec<(String, Vec<u8>)> = vec![("none".into(), Vec::new())];
    variants.push(("head-64k".into(), {
        let mut d: Vec<u8> = docs
            .iter()
            .take(64)
            .flat_map(|d| d[44..].iter().copied())
            .collect();
        d.truncate(64 << 10);
        d
    }));
    variants.push((
        "spread-64x1k".into(),
        spread
            .iter()
            .step_by(2000 / 64)
            .take(64)
            .flat_map(|&i| docs[i][44..].iter().take(1024).copied())
            .collect(),
    ));
    for (len, size) in [
        (16, 64usize << 10),
        (32, 64 << 10),
        (32, 32 << 10),
        (32, 16 << 10),
        (64, 64 << 10),
    ] {
        variants.push((
            format!("shingle{len}-{}k", size >> 10),
            shingles(&spread, len, size),
        ));
    }
    variants.push((
        "shingle32-64k-first2000".into(),
        shingles(&head, 32, 64 << 10),
    ));
    for (name, dict) in &variants {
        let start = Instant::now();
        let packed: Vec<Vec<u8>> = docs
            .iter()
            .map(|d| lz4_flex::block::compress_prepend_size_with_dict(d, dict))
            .collect();
        let compress_ms = ms(start);
        let bytes: usize = packed.iter().map(Vec::len).sum();
        for (d, p) in docs.iter().zip(&packed) {
            assert_eq!(
                &lz4_flex::block::decompress_size_prepended_with_dict(p, dict).unwrap(),
                d
            );
        }
        let mut best = f64::MAX;
        for _ in 0..5 {
            let start = Instant::now();
            let mut check = 0usize;
            for page in &pages {
                for &id in page {
                    check +=
                        lz4_flex::block::decompress_size_prepended_with_dict(&packed[id], dict)
                            .unwrap()
                            .len();
                }
            }
            assert!(check > 0);
            best = best.min(ms(start) / pages.len() as f64);
        }
        // Holdout: the second half only (dictionaries built from the first
        // 2000 documents never saw it).
        let second: usize = packed[N / 2..].iter().map(Vec::len).sum();
        emit(
            json!({"mode":"disk-probe","part":"lz4","dict":name,"dict_bytes":dict.len(),"raw":raw,"packed":bytes,"second_half_packed":second,"ratio":raw as f64 / bytes as f64,"compress_ms":compress_ms,"page50_ms_best_of5":best}),
        );
    }
    Ok(())
}

/// LZ4 block decode into `out[start..start + raw]`, where `out[..start]`
/// is the dictionary: dictionary matches are ordinary back references.
/// `out` must hold `start + raw + 32` bytes (wild copies stay inside).
fn lz4_prefix_decode(input: &[u8], out: &mut [u8], start: usize, raw: usize) -> Option<usize> {
    let end = start + raw;
    let (mut i, mut o) = (0usize, start);
    // Hot path bounds: 16 literal bytes and a 2-byte offset readable, and
    // 16 + 18 bytes writable after `o` (`out` has 32 bytes of slack).
    let safe_in = input.len().saturating_sub(18);
    let safe_out = end.saturating_sub(2);
    loop {
        let token = *input.get(i)?;
        i += 1;
        let (lit, code) = ((token >> 4) as usize, (token & 15) as usize);
        if lit < 15 && code < 15 && i <= safe_in && o + lit < safe_out {
            let src: &[u8; 16] = input[i..i + 16].try_into().unwrap();
            out[o..o + 16].copy_from_slice(src);
            i += lit;
            o += lit;
            let off = u16::from_le_bytes([input[i], input[i + 1]]) as usize;
            i += 2;
            let ml = code + 4;
            if off == 0 || off > o || o + ml > end {
                return None;
            }
            let from = o - off;
            if off >= 18 {
                let (done, rest) = out.split_at_mut(o);
                let src: &[u8; 18] = done[from..from + 18].try_into().unwrap();
                rest[..18].copy_from_slice(src);
            } else {
                for k in 0..ml {
                    out[o + k] = out[from + k];
                }
            }
            o += ml;
            continue;
        }
        let mut lit = lit;
        if lit == 15 {
            loop {
                let b = *input.get(i)?;
                i += 1;
                lit += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        if o + lit > end {
            return None;
        }
        out[o..o + lit].copy_from_slice(input.get(i..i + lit)?);
        i += lit;
        o += lit;
        if i == input.len() {
            break;
        }
        let off = u16::from_le_bytes([*input.get(i)?, *input.get(i + 1)?]) as usize;
        i += 2;
        let mut ml = code + 4;
        if code == 15 {
            loop {
                let b = *input.get(i)?;
                i += 1;
                ml += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        if off == 0 || off > o || o + ml > end {
            return None;
        }
        let from = o - off;
        if off >= ml {
            let (done, rest) = out.split_at_mut(o);
            rest[..ml].copy_from_slice(&done[from..from + ml]);
        } else {
            for k in 0..ml {
                out[o + k] = out[from + k];
            }
        }
        o += ml;
    }
    (o == end).then_some(raw)
}

/// Decode cost (13 Dec): plain per-document LZ4, `lz4_flex` with a
/// dictionary, and the same dictionary bytes decoded with the dictionary
/// placed before the output (`lz4_prefix_decode`).
fn decode_probe() -> Result<()> {
    let mut corpus = corpus()?;
    let mut docs = Vec::with_capacity(N);
    for id in 0..N {
        let d = original(&mut corpus, id)?;
        let mut b = serde_json::to_vec(&d.fields)?;
        b.extend_from_slice(d.title.as_bytes());
        b.extend_from_slice(d.text.as_bytes());
        docs.push(b);
    }
    let dict: Vec<u8> = (0..64)
        .map(|i| i * (N / 64))
        .flat_map(|i| docs[i].iter().take(1024).copied())
        .collect();
    let plain: Vec<Vec<u8>> = docs.iter().map(|d| lz4_flex::block::compress(d)).collect();
    let packed: Vec<Vec<u8>> = docs
        .iter()
        .map(|d| lz4_flex::block::compress_with_dict(d, &dict))
        .collect();
    let pages: Vec<Vec<usize>> = (0..200).map(|p| (0..50).map(|i| (p * 241 + i * 7) % N).collect()).collect();
    let all: Vec<usize> = (0..N).collect();
    let mut buffer = dict.clone();
    let mut out = Vec::new();
    // Every document decodes equal in all three ways.
    for id in 0..N {
        out.clear();
        out.resize(docs[id].len(), 0);
        lz4_flex::block::decompress_into_with_dict(&packed[id], &mut out, &dict).unwrap();
        assert_eq!(out, docs[id]);
        buffer.resize(dict.len() + docs[id].len() + 32, 0);
        lz4_prefix_decode(&packed[id], &mut buffer, dict.len(), docs[id].len()).unwrap();
        assert_eq!(&buffer[dict.len()..dict.len() + docs[id].len()], &docs[id][..]);
    }
    for (set, ids) in [("pages", pages.concat()), ("all", all)] {
        for way in ["plain", "lz4_flex-dict", "prefix-own", "plain-own"] {
            let mut best = f64::MAX;
            for _ in 0..5 {
                let start = Instant::now();
                let mut check = 0usize;
                for &id in &ids {
                    let raw = docs[id].len();
                    match way {
                        "plain" => {
                            out.clear();
                            out.resize(raw, 0);
                            check += lz4_flex::block::decompress_into(&plain[id], &mut out).unwrap();
                        }
                        "lz4_flex-dict" => {
                            out.clear();
                            out.resize(raw, 0);
                            check += lz4_flex::block::decompress_into_with_dict(&packed[id], &mut out, &dict).unwrap();
                        }
                        "prefix-own" => {
                            buffer.resize(dict.len() + raw + 32, 0);
                            check += lz4_prefix_decode(&packed[id], &mut buffer, dict.len(), raw).unwrap();
                        }
                        _ => {
                            out.clear();
                            out.resize(raw + 32, 0);
                            check += lz4_prefix_decode(&plain[id], &mut out, 0, raw).unwrap();
                        }
                    }
                }
                assert!(check > 0);
                best = best.min(ms(start));
            }
            emit(json!({"mode":"decode-probe","set":set,"way":way,"documents":ids.len(),"best_of5_ms":best,"us_per_document":best * 1000.0 / ids.len() as f64}));
        }
    }
    Ok(())
}

#[path = "../../../src/payload/dict_lz4.rs"]
#[allow(dead_code)]
mod dict_lz4;

/// Dictionary compression cost (14 Dec): `lz4_flex::compress_with_dict`
/// (rebuilds its table from the dictionary per document) against the
/// engine's prepared-table encoder, same 50k documents and dictionary.
fn encode_probe() -> Result<()> {
    let mut corpus = corpus()?;
    let mut docs = Vec::with_capacity(N);
    for id in 0..N {
        let d = original(&mut corpus, id)?;
        let mut b = serde_json::to_vec(&d.fields)?;
        b.extend_from_slice(d.title.as_bytes());
        b.extend_from_slice(d.text.as_bytes());
        docs.push(b);
    }
    // Same range the engine compresses (128 B .. 256 KiB).
    let docs: Vec<Vec<u8>> = docs.into_iter().filter(|d| (128..256 * 1024).contains(&d.len())).collect();
    let dict: Vec<u8> = (0..64)
        .map(|i| i * (docs.len() / 64))
        .flat_map(|i| docs[i].iter().take(1024).copied())
        .collect();
    let raw: usize = docs.iter().map(Vec::len).sum();
    // Every prepared-encoder block decodes back (checked outside the timing).
    {
        let mut encoder = dict_lz4::DictEncoder::new(&dict);
        let (mut out, mut back) = (Vec::new(), Vec::new());
        for d in &docs {
            out.clear();
            if encoder.compress(d, d.len(), &mut out) {
                back.clear();
                back.resize(d.len(), 0);
                lz4_flex::block::decompress_into_with_dict(&out, &mut back, &dict).unwrap();
                assert_eq!(&back, d);
            }
        }
    }
    // Size, encode and decode cost (prefix decoder) per configuration.
    let mut configs: Vec<(String, Option<(u32, usize)>)> = vec![("lz4_flex-dict".into(), None)];
    for bits in [13u32, 14, 15] {
        for min in [4usize, 5, 6, 7] {
            configs.push((format!("prepared-b{bits}-m{min}"), Some((bits, min))));
        }
    }
    let mut buffer = dict.clone();
    for (name, config) in configs {
        let mut blocks: Vec<Option<Vec<u8>>> = Vec::with_capacity(docs.len());
        let mut encode_best = f64::MAX;
        for _ in 0..3 {
            blocks.clear();
            let start = Instant::now();
            match config {
                None => {
                    for d in &docs {
                        let b = lz4_flex::block::compress_with_dict(d, &dict);
                        blocks.push((b.len() + 12 < d.len()).then_some(b));
                    }
                }
                Some((bits, min)) => {
                    let mut encoder = dict_lz4::DictEncoder::with(&dict, bits, min);
                    for d in &docs {
                        let mut out = Vec::new();
                        let ok = encoder.compress(d, d.len() - 13, &mut out);
                        blocks.push(ok.then_some(out));
                    }
                }
            }
            encode_best = encode_best.min(ms(start));
        }
        let bytes: usize = blocks.iter().zip(&docs).map(|(b, d)| b.as_ref().map_or(d.len(), |b| b.len() + 12)).sum();
        let mut decode_best = f64::MAX;
        for _ in 0..5 {
            let start = Instant::now();
            for (b, d) in blocks.iter().zip(&docs) {
                if let Some(b) = b {
                    buffer.truncate(dict.len());
                    buffer.resize(dict.len() + d.len() + 32, 0);
                    lz4_prefix_decode(b, &mut buffer, dict.len(), d.len()).unwrap();
                }
            }
            decode_best = decode_best.min(ms(start));
        }
        // Correctness outside the timing.
        for (b, d) in blocks.iter().zip(&docs) {
            if let Some(b) = b {
                buffer.truncate(dict.len());
                buffer.resize(dict.len() + d.len() + 32, 0);
                lz4_prefix_decode(b, &mut buffer, dict.len(), d.len()).unwrap();
                assert_eq!(&buffer[dict.len()..dict.len() + d.len()], &d[..]);
            }
        }
        emit(json!({"mode":"encode-probe","way":name,"documents":docs.len(),"raw_bytes":raw,"stored_bytes":bytes,
            "encode_us_per_document":encode_best * 1000.0 / docs.len() as f64,
            "decode_us_per_document":decode_best * 1000.0 / docs.len() as f64}));
    }
    Ok(())
}

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    assert!(
        (3..=5).contains(&args.len()),
        "expected arm mode path [block samples]"
    );
    let arm = match args[0].as_str() {
        "fdb" => Arm::Fdb,
        "fdb-layer" => Arm::FdbLayer,
        "tantivy" => Arm::Tantivy,
        "sqlite" => Arm::Sqlite,
        _ => return Err("unknown arm".into()),
    };
    let path = Path::new(&args[2]);
    match args[1].as_str() {
        "seed" => seed(arm, path),
        "verify" => checked(arm, path),
        "open" => open_probe(arm, path),
        "idle" => idle(arm, path),
        "matrix" => matrix(arm, path, args[3].parse()?, args[4].parse()?),
        "visibility" => visibility(arm, path, args.get(3).map_or(Ok(0), |arg| arg.parse())?),
        "large" => large(arm, path, args[3].parse()?),
        "large-maintain" => large_maintain(arm, path),
        "probe" => probe(arm, path, args[3].parse()?),
        "merge-all" => merge_all(path),
        "compress-probe" => compress_probe(),
        "disk-probe" => disk_probe(),
        "decode-probe" => decode_probe(),
        "encode-probe" => encode_probe(),
        _ => Err("unknown mode".into()),
    }
}
