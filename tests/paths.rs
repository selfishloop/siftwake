//! Every public write, open and read path against one independent model.
//!
//! - Writes: `commit` (small commits stay in the WAL layer), `commit` with a
//!   `flush` after each (one run per commit), `commit_chunked`.
//! - States: right after the writes (many runs, WAL layer), after
//!   maintenance (merged runs, derived caches), reopened `Check::Sealed`
//!   (the default) and reopened `Check::Strict`.
//! - Reads: `Database::search`, `Database::search_cancellable`,
//!   `Snapshot::search`, `Snapshot::search_cancellable`.
//! - Queries: key order (first page, exact count, offsets), field order,
//!   every `Match`, `Hits::Full` and `Hits::Keys`.
//!
//! Each combination must return exactly the model's page.
use siftwake::{
    CancelToken, Check, Count, Database, Document, Guard, Hits, Key, Match, MatchTotal, Mutation,
    Options, Page, Query, Sort, SortOrder,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "siftwake-paths-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| {
            match c {
                'I' | 'İ' | 'ı' => 'i',
                'Ç' | 'ç' => 'c',
                'Ğ' | 'ğ' => 'g',
                'Ö' | 'ö' => 'o',
                'Ş' | 'ş' => 's',
                'Ü' | 'ü' => 'u',
                _ => c,
            }
            .to_lowercase()
        })
        .collect()
}

fn term_matches(title: &str, text: &str, term: &str, mode: Match) -> bool {
    [title, text].iter().any(|field| {
        let folded = fold(field);
        let words = || {
            folded
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
        };
        match mode {
            Match::Substring => folded.contains(term),
            Match::Prefix => words().any(|w| w.starts_with(term)),
            Match::Word => words().any(|w| w == term),
        }
    })
}

const WORDS: &[&str] = &[
    "Kartal",
    "kartalın",
    "(kartal)",
    "Ankara'nın",
    "kitaplarımızdan",
    "rapor2024",
    "Şirket",
    "ve",
    "veri",
    "(ve",
    "x-ve",
    "tal",
    "İstanbul",
    "ışık",
    "zeytin;",
    "limon",
];
const QUERIES: &[&str] = &[
    "kartal",
    "kar",
    "ankara",
    "ve",
    "tal",
    "istanbul",
    "isik",
    "kartal ve",
    "yok",
    "",
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Writer {
    Commit,
    Flushed,
    Chunked,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// (title, text, mtime, version)
type Row = (String, String, i64, u64);
/// id -> row
type Model = BTreeMap<String, Row>;

fn open(dir: &Path, check: Check) -> Database {
    Database::open_with_options(
        dir,
        Options {
            check,
            ..Options::default()
        },
    )
    .unwrap()
}

/// Small batches of puts, updates and deletes over 150 keys.
fn write(db: &mut Database, model: &mut Model, rng: &mut Rng, writer: Writer, batches: usize) {
    for _ in 0..batches {
        let mut batch = BTreeMap::new();
        for _ in 0..1 + rng.next() % 12 {
            let id = format!("{:03}", rng.next() % 150);
            if model.contains_key(&id) && rng.next().is_multiple_of(5) {
                batch.insert(id, None);
                continue;
            }
            let pick = |rng: &mut Rng, n: u64| {
                (0..1 + rng.next() % n)
                    .map(|_| WORDS[(rng.next() % WORDS.len() as u64) as usize])
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let title = pick(rng, 2);
            let text = pick(rng, 6);
            batch.insert(id, Some((title, text, (rng.next() % 50) as i64)));
        }
        let mutations: Vec<Mutation> = batch
            .iter()
            .map(|(id, change)| match change {
                Some((title, text, mtime)) => Mutation::Put {
                    document: Document {
                        key: Key::new("shared", "m", id),
                        title: title.clone(),
                        text: text.clone(),
                        fields: BTreeMap::from([("mtime".into(), (*mtime).into())]),
                        links: vec![],
                    },
                    guard: Guard::Any,
                },
                None => Mutation::Delete {
                    key: Key::new("shared", "m", id),
                    guard: Guard::Any,
                },
            })
            .collect();
        // A chunked call gives each chunk its own sequence, in input order.
        let chunks = match writer {
            Writer::Commit => vec![(db.commit(mutations).unwrap(), batch.len())],
            Writer::Flushed => {
                let sequence = db.commit(mutations).unwrap();
                db.flush().unwrap();
                vec![(sequence, batch.len())]
            }
            Writer::Chunked => {
                let report = db.commit_chunked(mutations).unwrap();
                report
                    .sequences
                    .into_iter()
                    .zip(report.chunk_sizes)
                    .collect()
            }
        };
        let mut versions = Vec::new();
        for (seq, size) in chunks {
            versions.extend(std::iter::repeat_n(seq, size));
        }
        assert_eq!(versions.len(), batch.len());
        for ((id, change), version) in batch.into_iter().zip(versions) {
            match change {
                Some((title, text, mtime)) => {
                    model.insert(id, (title, text, mtime, version));
                }
                None => {
                    model.remove(&id);
                }
            }
        }
    }
}

fn queries() -> Vec<Query> {
    let mut out = Vec::new();
    for text in QUERIES {
        for matching in [Match::Prefix, Match::Word, Match::Substring] {
            for (count, offset, limit) in [
                (Count::Fast, 0, 5),
                (Count::Fast, 0, 200),
                (Count::Exact, 0, 5),
                (Count::Exact, 3, 7),
                (Count::Exact, 2, 1000),
                // offset + limit above 4096: the direct-slot exact path, which
                // the cancellable search once refused.
                (Count::Exact, 4095, 2),
                (Count::Fast, 5000, 1000),
            ] {
                for hits in [Hits::Full, Hits::Keys] {
                    let mut q = Query::new("shared");
                    q.collection = Some("m".into());
                    q.text = (*text).into();
                    q.matching = matching;
                    q.count = count;
                    q.offset = offset;
                    q.limit = limit;
                    q.hits = hits;
                    out.push(q);
                }
            }
            for limit in [3, 200] {
                let mut q = Query::new("shared");
                q.collection = Some("m".into());
                q.text = (*text).into();
                q.matching = matching;
                q.limit = limit;
                q.sort = Sort::field("mtime", SortOrder::Desc);
                out.push(q);
            }
        }
    }
    out
}

/// The page the model says `q` must return: ids, versions and the total.
fn expected(model: &Model, q: &Query) -> (Vec<(String, u64)>, MatchTotal) {
    let terms: Vec<String> = q.text.split_whitespace().map(fold).collect();
    let mut all: Vec<(&String, &Row)> = model
        .iter()
        .filter(|(_, (title, text, _, _))| {
            terms
                .iter()
                .all(|t| term_matches(title, text, t, q.matching))
        })
        .collect();
    if let Sort::Field { .. } = q.sort {
        all.sort_by_key(|(id, (_, _, mtime, _))| (-mtime, (*id).clone()));
        let hits: Vec<_> = all
            .iter()
            .take(q.limit)
            .map(|(id, d)| ((*id).clone(), d.3))
            .collect();
        let total = if all.len() >= q.limit {
            MatchTotal::AtLeast(q.limit)
        } else {
            MatchTotal::Exact(all.len())
        };
        return (hits, total);
    }
    let hits: Vec<_> = all
        .iter()
        .skip(q.offset)
        .take(q.limit)
        .map(|(id, d)| ((*id).clone(), d.3))
        .collect();
    let first = q.count == Count::Fast && q.offset == 0 && q.limit <= 200;
    let total = if first && all.len() > q.limit {
        MatchTotal::AtLeast(q.limit)
    } else {
        MatchTotal::Exact(all.len())
    };
    (hits, total)
}

fn assert_page(page: &Page, model: &Model, q: &Query, tag: &str) {
    let (hits, total) = expected(model, q);
    let got: Vec<_> = page
        .hits
        .iter()
        .map(|h| (h.key.id.clone(), h.version))
        .collect();
    assert_eq!(got, hits, "{tag}: {q:?}");
    assert_eq!(page.total, total, "{tag}: {q:?}");
    for h in &page.hits {
        match q.hits {
            Hits::Keys => assert!(h.document.is_none(), "{tag}"),
            Hits::Full => {
                let d = h.document.as_ref().expect("full hit");
                let m = &model[&h.key.id];
                assert_eq!((&d.title, &d.text), (&m.0, &m.1), "{tag}: {}", h.key.id);
            }
        }
    }
}

fn check_all(db: &mut Database, model: &Model, tag: &str) {
    let reader = db.snapshot_reader().unwrap();
    let snapshot = reader.acquire().unwrap();
    let token = CancelToken::new();
    for q in queries() {
        assert_page(&db.search(&q).unwrap(), model, &q, &format!("{tag} search"));
        assert_page(
            &db.search_cancellable(&q, &token).unwrap(),
            model,
            &q,
            &format!("{tag} search_cancellable"),
        );
        assert_page(
            &snapshot.search(&q).unwrap(),
            model,
            &q,
            &format!("{tag} snapshot"),
        );
        assert_page(
            &snapshot.search_cancellable(&q, &token).unwrap(),
            model,
            &q,
            &format!("{tag} snapshot cancellable"),
        );
    }
}

#[test]
fn every_write_open_and_read_path_returns_the_model_page() {
    for writer in [Writer::Commit, Writer::Flushed, Writer::Chunked] {
        let t = Temp::new();
        let mut db = open(&t.0, Check::Sealed);
        let mut model = Model::new();
        let mut rng = Rng(0x5eed_0001 + writer as u64);
        write(&mut db, &mut model, &mut rng, writer, 40);
        // Each writer really took its own path.
        let stats = db.stats().unwrap();
        if writer != Writer::Flushed {
            assert!(
                stats.segments == 0 && stats.delta_keys > 0,
                "{writer:?} kept writes in the WAL"
            );
        } else {
            assert!(
                stats.segments > 1 && stats.delta_keys == 0,
                "{writer:?} wrote runs"
            );
        }
        check_all(&mut db, &model, &format!("{writer:?} written"));
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        check_all(&mut db, &model, &format!("{writer:?} maintained"));
        write(&mut db, &mut model, &mut rng, writer, 10);
        drop(db);
        for check in [Check::Sealed, Check::Strict] {
            let mut db = open(&t.0, check);
            check_all(&mut db, &model, &format!("{writer:?} reopened {check:?}"));
        }
    }
}
