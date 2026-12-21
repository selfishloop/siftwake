//! The single `search` entry point: every path it chooses (first page,
//! exact count, cancellable, snapshot, after merge and reopen) returns the
//! page of a brute-force model, with an honest total.
use siftwake::{
    Count, Database, Document, Guard, Key, MatchTotal, Mutation, Query, Sort, SortOrder,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "siftwake-search-api-{}-{}",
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

/// id -> (text, mtime)
type Model = BTreeMap<String, (String, i64)>;

const WORDS: &[&str] = &["kartal", "zeytin", "limon", "pusula", "orman", "deniz"];
const TEXTS: &[&str] = &["", "kartal", "zeytin limon", "pus", "an", "yokboylekelime"];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn write(db: &mut Database, model: &mut Model, rng: &mut Rng, count: usize) {
    let mut batch = BTreeMap::new();
    for _ in 0..count {
        let id = format!("{:04}", rng.next() % 600);
        let words = 1 + rng.next() % 3;
        let text = (0..words)
            .map(|_| WORDS[(rng.next() % WORDS.len() as u64) as usize])
            .collect::<Vec<_>>()
            .join(" ");
        batch.insert(id, (text, (rng.next() % 5000) as i64));
    }
    let mut mutations = Vec::new();
    for (id, (text, mtime)) in batch {
        let key = Key::new("shared", "files", &id);
        if rng.next().is_multiple_of(12) {
            mutations.push(Mutation::Delete {
                key,
                guard: Guard::Any,
            });
            model.remove(&id);
        } else {
            mutations.push(Mutation::Put {
                document: Document {
                    key,
                    title: String::new(),
                    text: text.clone(),
                    fields: BTreeMap::from([("mtime".into(), mtime.into())]),
                    links: vec![],
                },
                guard: Guard::Any,
            });
            model.insert(id, (text, mtime));
        }
    }
    db.commit(mutations).unwrap();
}

fn matching(model: &Model, text: &str) -> Vec<String> {
    let terms: Vec<&str> = text.split_whitespace().collect();
    model
        .iter()
        .filter(|(_, (t, _))| terms.iter().all(|term| t.contains(term)))
        .map(|(id, _)| id.clone())
        .collect()
}

fn query(text: &str, offset: usize, limit: usize, count: Count) -> Query {
    let mut q = substring_query("shared");
    q.collection = Some("files".into());
    q.text = text.into();
    q.offset = offset;
    q.limit = limit;
    q.count = count;
    q
}

fn ids(page: &siftwake::Page) -> Vec<String> {
    page.hits.iter().map(|d| d.key.id.clone()).collect()
}

/// The total `search` must report: exact unless a first page stopped early.
fn total(all: usize, offset: usize, limit: usize, count: Count) -> MatchTotal {
    let first = count == Count::Fast && offset == 0 && limit <= 200;
    if first && all > limit {
        MatchTotal::AtLeast(limit)
    } else {
        MatchTotal::Exact(all)
    }
}

/// Every key-order shape against the model, on the writer, cancellable and
/// on a snapshot.
fn check(db: &mut Database, model: &Model, label: &str) {
    let reader = db.snapshot_reader().unwrap();
    let snapshot = reader.acquire().unwrap();
    let token = siftwake::CancelToken::new();
    for text in TEXTS {
        let all = matching(model, text);
        for count in [Count::Fast, Count::Exact] {
            for (offset, limit) in [
                (0, 1),
                (0, 7),
                (0, 50),
                (0, 200),
                (0, 201),
                (3, 50),
                (40, 1000),
            ] {
                let q = query(text, offset, limit, count);
                let want: Vec<String> = all.iter().skip(offset).take(limit).cloned().collect();
                let expect = total(all.len(), offset, limit, count);
                let tag = format!("{label}: {text:?} {count:?} {offset}+{limit}");
                let page = db.search(&q).unwrap();
                assert_eq!(ids(&page), want, "{tag}");
                assert_eq!(page.total, expect, "{tag}");
                {
                    let cancellable = db.search_cancellable(&q, &token).unwrap();
                    assert_eq!(ids(&cancellable), want, "{tag} cancellable");
                    assert_eq!(cancellable.total, expect, "{tag} cancellable");
                }
                let snap = snapshot.search(&q).unwrap();
                assert_eq!(ids(&snap), want, "{tag} snapshot");
                assert_eq!(snap.total, expect, "{tag} snapshot");
            }
        }
        // Newest first: the mtime field, ties by key.
        newest(db, &snapshot, model, &all, text, label);
    }
}

fn newest(
    db: &Database,
    snapshot: &siftwake::Snapshot,
    model: &Model,
    all: &[String],
    text: &str,
    label: &str,
) {
    {
        let mut ranked: Vec<(i64, String)> =
            all.iter().map(|id| (-model[id].1, id.clone())).collect();
        ranked.sort();
        let want: Vec<String> = ranked.into_iter().take(50).map(|(_, id)| id).collect();
        let mut q = query(text, 0, 50, Count::Fast);
        q.sort = Sort::field("mtime", SortOrder::Desc);
        assert_eq!(
            ids(&db.search(&q).unwrap()),
            want,
            "{label}: newest {text:?}"
        );
        assert_eq!(
            ids(&snapshot.search(&q).unwrap()),
            want,
            "{label}: newest snapshot"
        );
    }
}

#[test]
fn every_search_path_matches_the_model() {
    let t = Temp::new();
    let mut model = Model::new();
    let mut rng = Rng(0x5eed_1234);
    let mut db = Database::open(&t.0).unwrap();
    for _ in 0..3 {
        write(&mut db, &mut model, &mut rng, 260);
        db.flush().unwrap();
    }
    write(&mut db, &mut model, &mut rng, 40);
    check(&mut db, &model, "runs + delta");
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    check(&mut db, &model, "merged + caches");
    write(&mut db, &mut model, &mut rng, 30);
    check(&mut db, &model, "caches + delta");
    drop(db);
    let mut db = Database::open(&t.0).unwrap();
    check(&mut db, &model, "reopened");
}

#[test]
fn queries_without_sort_and_count_read_as_key_order_and_fast() {
    let q: Query = serde_json::from_str(r#"{"scope":"shared","text":"x"}"#).unwrap();
    assert_eq!((q.sort, q.count), (Sort::Key, Count::Fast));
    let q: Query = serde_json::from_str(
        r#"{"scope":"shared","count":"exact","sort":{"field":{"name":"size","order":"asc"}}}"#,
    )
    .unwrap();
    assert_eq!(q.count, Count::Exact);
    assert_eq!(q.sort, Sort::field("size", SortOrder::Asc));
    let page = serde_json::to_value(siftwake::Page::default()).unwrap();
    assert_eq!(page["total"], serde_json::json!({"exact": 0}));
}

#[test]
fn limits_are_checked_on_every_path() {
    let t = Temp::new();
    let db = Database::open(&t.0).unwrap();
    for count in [Count::Fast, Count::Exact] {
        assert!(db.search(&query("", 0, 0, count)).is_err());
        assert!(db.search(&query("", 0, 1001, count)).is_err());
    }
}

/// These tests cover substring matching: queries match inside words.
fn substring_query(scope: &str) -> siftwake::Query {
    let mut q = siftwake::Query::new(scope);
    q.matching = siftwake::Match::Substring;
    q
}

/// A first page whose range covers more values, or whose word is in more
/// documents, than the page's posting workspace holds.
#[test]
fn a_first_page_answers_however_many_postings_match() {
    let dir = std::env::temp_dir().join(format!("siftwake-wide-range-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut db = siftwake::Database::open(&dir).unwrap();
    const N: i64 = 2500;
    for part in (0..N).collect::<Vec<_>>().chunks(500) {
        db.commit(part.iter().map(|&n| {
            siftwake::Mutation::Put {
                document: siftwake::Document {
                    key: siftwake::Key::new("shared", "files", &format!("{n:06}")),
                    title: String::new(),
                    text: "ortak".into(),
                    fields: [
                        ("mtime".to_string(), serde_json::json!(N - n)),
                        ("size".to_string(), serde_json::json!(n * 10)),
                    ]
                    .into(),
                    links: vec![],
                },
                guard: siftwake::Guard::Any,
            }
        }))
        .unwrap();
    }
    for maintained in [false, true] {
        if maintained {
            db.maintain_idle().unwrap();
            db.wait_for_derived_indexes().unwrap();
        }
        for (min, text) in [(0, ""), (30, ""), (30, "ortak"), (30, "o")] {
            let mut q = siftwake::Query::new("shared");
            q.text = text.into();
            q.limit = 5;
            q.ranges.push(siftwake::Range {
                field: "size".into(),
                min,
                max: i64::MAX,
            });
            let ids = |q: &siftwake::Query| -> Vec<i64> {
                let page = db
                    .search(q)
                    .unwrap_or_else(|e| panic!("{maintained} {q:?}: {e}"));
                page.hits
                    .iter()
                    .map(|h| h.key.id.parse().unwrap())
                    .collect()
            };
            let first = min / 10;
            assert_eq!(ids(&q), (first..first + 5).collect::<Vec<_>>());
            q.sort = siftwake::Sort::field("mtime", siftwake::SortOrder::Asc);
            assert_eq!(ids(&q), (N - 5..N).rev().collect::<Vec<_>>());
            q.sort = siftwake::Sort::field("mtime", siftwake::SortOrder::Desc);
            assert_eq!(ids(&q), (first..first + 5).collect::<Vec<_>>());
        }
    }
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}
