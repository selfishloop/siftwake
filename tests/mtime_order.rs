//! Experimental ranked first page: `mtime DESC, key ASC` equals a brute-force
//! model with and without caches, and a damaged or stale cache never returns
//! a wrong order.
use serde_json::json;
#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{Database, Document, Guard, Key, MatchTotal, Mutation, Query};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "siftwake-order-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const WORDS: &[&str] = &[
    "kendisine",
    "çıkacağını",
    "ışık",
    "ormanların",
    "olduğu",
    "büyük",
    "ve",
    "zafer",
    "güzeli",
    "İstanbul",
    "a-b",
    "x",
];
const QUERIES: &[&str] = &[
    "",
    "kendi",
    "kendisine çıkacağını",
    "ışık",
    "orman",
    "olduğu büyük",
    "ve",
    "zafer güzeli",
    "qqqq",
    "a-b",
    "x",
    // A dictionary term with one the dictionary can not answer: the run's
    // candidates come from the dictionary and the other term is verified.
    "orman a-b",
    "ve x",
];
const LIMITS: &[usize] = &[1, 7, 50, 199, 200];

fn fold(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            match c {
                'İ' | 'ı' => 'i',
                'Ş' | 'ş' => 's',
                'Ğ' | 'ğ' => 'g',
                'Ç' | 'ç' => 'c',
                'Ö' | 'ö' => 'o',
                'Ü' | 'ü' => 'u',
                x => x,
            }
            .to_lowercase()
        })
        .collect()
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn pick(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[derive(Clone)]
struct Row {
    text: String,
    /// `None`: no integer `mtime` field; ranks as `i64::MIN`.
    mtime: Option<i64>,
}
type Model = BTreeMap<String, Row>;

fn doc(id: &str, row: &Row, odd_field: bool) -> Mutation {
    let mut fields = BTreeMap::new();
    match row.mtime {
        Some(m) => {
            fields.insert("mtime".into(), json!(m));
        }
        None if odd_field => {
            fields.insert("mtime".into(), json!("not a number"));
        }
        None => {}
    }
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", id),
            title: String::new(),
            text: row.text.clone(),
            fields,
            links: vec![],
        },
        guard: Guard::Any,
    }
}

fn random_row(rng: &mut Rng) -> Row {
    let words = 1 + rng.pick(12);
    let text = (0..words)
        .map(|_| WORDS[rng.pick(WORDS.len())])
        .collect::<Vec<_>>()
        .join(" ");
    // Small value range forces many equal mtimes; a few have none.
    let mtime = match rng.pick(10) {
        0 => None,
        1 => Some(-(rng.pick(5) as i64)),
        _ => Some(rng.pick(40) as i64 * 1_000_000_007),
    };
    Row { text, mtime }
}

/// Runs with replacements (mtime old→new→old), tombstones, then delta rows.
fn populate(dir: &Path, seed: u64) -> Model {
    let mut db = Database::open(dir).unwrap();
    let mut rng = Rng(seed);
    let mut model = Model::new();
    for round in 0..5 {
        let mut batch = BTreeMap::new();
        for _ in 0..120 {
            let id = format!("{:04}", rng.pick(260));
            if round > 0 && rng.pick(7) == 0 && model.contains_key(&id) {
                model.remove(&id);
                batch.insert(
                    id.clone(),
                    Mutation::Delete {
                        key: Key::new("shared", "files", &id),
                        guard: Guard::Any,
                    },
                );
                continue;
            }
            let mut row = random_row(&mut rng);
            if let Some(old) = model.get(&id).filter(|_| rng.pick(3) == 0) {
                // Same text, mtime moves back to an older value.
                row.text = old.text.clone();
                row.mtime = old.mtime.map(|m| m - 1);
            }
            let odd = rng.pick(2) == 0;
            batch.insert(id.clone(), doc(&id, &row, odd));
            model.insert(id, row);
        }
        db.commit(batch.into_values().collect::<Vec<_>>()).unwrap();
        if round < 4 {
            db.flush().unwrap();
        }
    }
    model
}

fn query(text: &str, limit: usize) -> Query {
    let mut q = Query::new("shared");
    q.collection = Some("files".into());
    q.text = text.into();
    q.limit = limit;
    q
}

fn expected(model: &Model, q: &str, limit: usize) -> (Vec<String>, MatchTotal) {
    let terms: Vec<String> = q.split_whitespace().map(fold).collect();
    let mut hits: Vec<(i64, &String)> = model
        .iter()
        .filter(|(_, r)| {
            let t = fold(&r.text);
            terms.iter().all(|term| t.contains(term))
        })
        .map(|(k, r)| (r.mtime.unwrap_or(i64::MIN), k))
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    let total = if hits.len() >= limit {
        MatchTotal::AtLeast(limit)
    } else {
        MatchTotal::Exact(hits.len())
    };
    (
        hits.into_iter()
            .take(limit)
            .map(|(_, k)| k.clone())
            .collect(),
        total,
    )
}

fn check(search: impl Fn(&Query) -> siftwake::Result<siftwake::Page>, model: &Model, label: &str) {
    for q in QUERIES {
        for &limit in LIMITS {
            let page = search(&query(q, limit)).unwrap();
            let ids: Vec<String> = page.hits.into_iter().map(|d| d.key.id).collect();
            let (want, total) = expected(model, q, limit);
            assert_eq!(ids, want, "{label}: {q:?} limit {limit}");
            assert_eq!(page.total, total, "{label}: {q:?} limit {limit} total");
        }
    }
}

fn files(dir: &Path, suffix: &str) -> Vec<PathBuf> {
    let mut out: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_str().is_some_and(|s| s.ends_with(suffix)))
        .collect();
    out.sort();
    out
}

#[test]
fn ranked_pages_equal_brute_force_with_and_without_caches() {
    for seed in [2, 13, 77] {
        let t = Temp::new();
        let model = populate(&t.0, seed);
        // Merges during populate write their outputs' order from the
        // writer's columns: check those, then rank with no cache at all.
        let db = Database::open(&t.0).unwrap();
        check(
            |q| db.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
            &model,
            "merge-written caches",
        );
        drop(db);
        for order in files(&t.0, ".order.idx") {
            fs::remove_file(order).unwrap();
        }
        let mut db = Database::open(&t.0).unwrap();
        assert_eq!(db.stats().unwrap().order_index_bytes, 0);
        check(
            |q| db.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
            &model,
            "no caches",
        );

        db.wait_for_derived_indexes().unwrap();
        assert!(!files(&t.0, ".order.idx").is_empty());
        drop(db);
        // Order caches without word dictionaries.
        for words in files(&t.0, ".words.idx") {
            fs::remove_file(words).unwrap();
        }
        let mut db = Database::open(&t.0).unwrap();
        assert!(db.stats().unwrap().order_index_bytes > 0);
        assert_eq!(db.stats().unwrap().word_index_bytes, 0);
        check(
            |q| db.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
            &model,
            "order only",
        );

        db.prepare_word_indexes().unwrap();
        drop(db);
        let mut db = Database::open(&t.0).unwrap();
        assert!(db.stats().unwrap().word_index_bytes > 0);
        check(
            |q| db.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
            &model,
            "order and words",
        );
        let reader = db.snapshot_reader().unwrap();
        let snapshot = reader.acquire().unwrap();
        check(
            |q| snapshot.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
            &model,
            "snapshot",
        );
        assert!(
            db.search(&sorted_by(
                &query("", 201),
                "mtime",
                siftwake::SortOrder::Desc
            ))
            .is_err()
        );
    }
}

#[test]
fn snapshot_keeps_its_order_while_the_writer_changes_mtime() {
    let t = Temp::new();
    let model = populate(&t.0, 5);
    let mut db = Database::open(&t.0).unwrap();
    db.wait_for_derived_indexes().unwrap();
    drop(db);
    let mut db = Database::open(&t.0).unwrap();
    let reader = db.snapshot_reader().unwrap();
    let snapshot = reader.acquire().unwrap();
    let (id, row) = model
        .iter()
        .next()
        .map(|(k, r)| (k.clone(), r.clone()))
        .unwrap();
    let newer = Row {
        text: row.text.clone(),
        mtime: Some(i64::MAX),
    };
    db.commit(vec![doc(&id, &newer, false)]).unwrap();
    let mut changed = model.clone();
    changed.insert(id.clone(), newer);
    check(
        |q| snapshot.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
        &model,
        "old snapshot",
    );
    check(
        |q| db.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
        &changed,
        "writer",
    );
    let first = db
        .search(&sorted_by(
            &query("", 1),
            "mtime",
            siftwake::SortOrder::Desc,
        ))
        .unwrap();
    assert_eq!(first.hits[0].key.id, id);
}

#[test]
fn damaged_stale_or_partial_order_cache_never_returns_a_wrong_order() {
    let t = Temp::new();
    let model = populate(&t.0, 9);
    let mut db = Database::open(&t.0).unwrap();
    db.wait_for_derived_indexes().unwrap();
    // Only the published runs' caches: a merge cut short when populate closed
    // its handle leaves its output's files until the next reclaim.
    let live: Vec<String> = siftwake::diag::DiagnosticInfo::segment_liveness(&db)
        .unwrap()
        .iter()
        .map(|s| format!("run-{:016x}.order.idx", s.source_id))
        .collect();
    drop(db);
    let caches: Vec<PathBuf> = files(&t.0, ".order.idx")
        .into_iter()
        .filter(|p| live.iter().any(|name| p.ends_with(name)))
        .collect();
    assert!(caches.len() >= 2);
    let original: Vec<Vec<u8>> = caches.iter().map(|p| fs::read(p).unwrap()).collect();

    // Header damage, another run's cache, a truncated cache: ignored.
    let mut header = original[0].clone();
    header[20] ^= 0x04;
    for bytes in [
        header,
        original[1].clone(),
        original[0][..original[0].len() / 2].to_vec(),
    ] {
        fs::write(&caches[0], &bytes).unwrap();
        let db = Database::open(&t.0).unwrap();
        assert!(
            db.stats().unwrap().order_index_bytes < original.iter().map(|b| b.len() as u64).sum()
        );
        check(
            |q| db.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
            &model,
            "ignored cache",
        );
    }

    // Column damage behind a valid header: found on first use, never used
    // and never reported as a corrupt database; maintenance replaces it.
    fs::write(&caches[0], &original[0]).unwrap();
    let mut damaged = original[0].clone();
    let at = damaged.len() - 3;
    damaged[at] ^= 0x01;
    fs::write(&caches[0], &damaged).unwrap();
    let mut db = Database::open(&t.0).unwrap();
    check(
        |q| db.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
        &model,
        "damaged columns",
    );
    db.wait_for_derived_indexes().unwrap();
    assert_ne!(fs::read(&caches[0]).unwrap(), damaged, "rebuilt");
    drop(db);

    // Rebuild after removal restores the cached path.
    fs::remove_file(&caches[0]).unwrap();
    let mut db = Database::open(&t.0).unwrap();
    db.wait_for_derived_indexes().unwrap();
    drop(db);
    let db = Database::open(&t.0).unwrap();
    assert_eq!(
        db.stats().unwrap().order_index_bytes,
        original.iter().map(|b| b.len() as u64).sum::<u64>()
    );
    check(
        |q| db.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
        &model,
        "rebuilt",
    );
}

#[test]
fn compaction_keeps_ranked_results_and_drops_retired_caches() {
    let t = Temp::new();
    let model = populate(&t.0, 21);
    let mut db = Database::open(&t.0).unwrap();
    db.wait_for_derived_indexes().unwrap();
    drop(db);
    let mut db = Database::open(&t.0).unwrap();
    db.compact().unwrap();
    db.maintain_idle().unwrap();
    check(
        |q| db.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
        &model,
        "after compaction",
    );
    db.wait_for_derived_indexes().unwrap();
    drop(db);
    let db = Database::open(&t.0).unwrap();
    check(
        |q| db.search(&sorted_by(q, "mtime", siftwake::SortOrder::Desc)),
        &model,
        "reopened",
    );
    // One order cache per live run: merged runs left none behind.
    assert_eq!(
        files(&t.0, ".order.idx").len(),
        files(&t.0, ".words.idx").len()
    );
}

fn sorted_by(q: &siftwake::Query, field: &str, order: siftwake::SortOrder) -> siftwake::Query {
    let mut q = q.clone();
    q.sort = siftwake::Sort::field(field, order);
    q
}
