//! Experimental background derived caches: maintenance prepares word and
//! mtime caches for new runs without a reopen, and results never change.
#![cfg(feature = "sorted-fields")]
use serde_json::json;
#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{Database, Document, Guard, Key, Mutation, Query};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "siftwake-derived-{}-{}",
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
    "ve",
    "zafer",
];
const QUERIES: &[&str] = &[
    "",
    "kendi",
    "kendisine çıkacağını",
    "ışık",
    "orman",
    "ve",
    "qqqq",
];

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

type Model = BTreeMap<String, (String, i64)>;

fn put(id: &str, text: &str, mtime: i64) -> Mutation {
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", id),
            title: String::new(),
            text: text.into(),
            fields: BTreeMap::from([("mtime".into(), json!(mtime))]),
            links: vec![],
        },
        guard: Guard::Any,
    }
}

fn query(text: &str, limit: usize) -> Query {
    let mut q = Query::new("shared");
    q.collection = Some("files".into());
    q.text = text.into();
    q.limit = limit;
    q
}

fn matching(model: &Model, q: &str) -> Vec<(i64, String)> {
    let terms: Vec<String> = q.split_whitespace().map(fold).collect();
    let mut hits: Vec<(i64, String)> = model
        .iter()
        .filter(|(_, (t, _))| terms.iter().all(|term| fold(t).contains(term)))
        .map(|(k, (_, m))| (*m, k.clone()))
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits
}

fn check(db: &Database, model: &Model, label: &str) {
    for q in QUERIES {
        let want = matching(model, q);
        let ranked: Vec<String> = db
            .search(&sorted_by(
                &query(q, 50),
                "mtime",
                siftwake::SortOrder::Desc,
            ))
            .unwrap()
            .hits
            .into_iter()
            .map(|d| d.document.key.id)
            .collect();
        let expect: Vec<String> = want.iter().take(50).map(|(_, k)| k.clone()).collect();
        assert_eq!(ranked, expect, "{label}: ranked {q:?}");
        let mut keys: Vec<String> = want.into_iter().map(|(_, k)| k).collect();
        keys.sort();
        let exact: Vec<String> = db
            .search(&exact_count(&query(q, 1000)))
            .unwrap()
            .hits
            .into_iter()
            .map(|d| d.document.key.id)
            .collect();
        assert_eq!(exact, keys, "{label}: exact {q:?}");
    }
}

fn write_round(db: &mut Database, model: &mut Model, round: u64) {
    let mut batch = Vec::new();
    for n in 0..80u64 {
        let id = format!("{:04}", (n * 7 + round * 31) % 200);
        let text = (0..1 + (n + round) % 5)
            .map(|i| WORDS[((n * 3 + i + round) % WORDS.len() as u64) as usize])
            .collect::<Vec<_>>()
            .join(" ");
        let mtime = ((n * 13 + round * 17) % 23) as i64;
        model.insert(id.clone(), (text.clone(), mtime));
        batch.push((id, text, mtime));
    }
    batch.sort();
    batch.dedup_by(|a, b| a.0 == b.0);
    // The model keeps the last write per key; the batch keeps the same one.
    let batch: Vec<Mutation> = batch
        .iter()
        .map(|(id, _, _)| {
            let (text, mtime) = &model[id];
            put(id, text, *mtime)
        })
        .collect();
    db.commit(batch).unwrap();
}

/// Open with `mtime` listed in `Options::sorted_fields` or not (listed is
/// the default).
fn open_order(dir: &std::path::Path, mtime: bool) -> Database {
    Database::open_with_options(
        dir,
        siftwake::Options {
            sorted_fields: if mtime { vec!["mtime".into()] } else { vec![] },
            ..Default::default()
        },
    )
    .unwrap()
}

/// Unlisted `mtime`: sorting by it is refused, key order still matches.
fn check_unlisted(db: &Database, model: &Model, label: &str) {
    for q in QUERIES {
        let ranked = db.search(&sorted_by(
            &query(q, 50),
            "mtime",
            siftwake::SortOrder::Desc,
        ));
        assert!(
            matches!(ranked, Err(siftwake::Error::Invalid(_))),
            "{label}: unlisted mtime must be refused"
        );
        let mut keys: Vec<String> = matching(model, q).into_iter().map(|(_, k)| k).collect();
        keys.sort();
        let exact: Vec<String> = db
            .search(&exact_count(&query(q, 1000)))
            .unwrap()
            .hits
            .into_iter()
            .map(|d| d.document.key.id)
            .collect();
        assert_eq!(exact, keys, "{label}: exact {q:?}");
    }
}

#[test]
fn the_order_cache_is_on_by_default() {
    assert_eq!(siftwake::Options::default().sorted_fields, vec!["mtime"]);
}

fn cache_files(dir: &std::path::Path, suffix: &str) -> std::collections::BTreeSet<String> {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.unwrap().file_name().to_str().map(str::to_owned))
        .filter(|n| n.ends_with(suffix))
        .collect()
}

#[test]
fn maintenance_attaches_caches_to_new_runs_without_reopen() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    let mut model = Model::new();
    let reader = db.snapshot_reader().unwrap();
    for round in 0..4 {
        write_round(&mut db, &mut model, round);
        db.flush().unwrap();
        let before = reader.acquire().unwrap();
        // The host polls between writes; the worker finishes in the background.
        let start = std::time::Instant::now();
        loop {
            let progressed = db.maintenance_tick().unwrap();
            let pending = db.stats().unwrap().word_index_bytes == 0
                || db.stats().unwrap().order_index_bytes == 0;
            if !progressed && !pending && start.elapsed() > std::time::Duration::from_millis(50) {
                break;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(30),
                "maintenance did not settle"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(
            db.stats().unwrap().word_index_bytes > 0 && db.stats().unwrap().order_index_bytes > 0,
            "caches attach without reopen"
        );
        check(&db, &model, &format!("round {round}"));
        // A snapshot taken before installation still answers correctly.
        for q in QUERIES {
            assert_eq!(
                before
                    .search(&sorted_by(
                        &query(q, 50),
                        "mtime",
                        siftwake::SortOrder::Desc
                    ))
                    .unwrap()
                    .hits
                    .len(),
                matching(&model, q).len().min(50)
            );
        }
    }
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert!(db.stats().unwrap().word_index_bytes > 0 && db.stats().unwrap().order_index_bytes > 0);
    let words = fs::read_dir(&t.0)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_str()
                .is_some_and(|n| n.ends_with(".words.idx"))
        })
        .count();
    assert!(words > 0);
    check(&db, &model, "after maintain_idle");
    let snapshot = reader.acquire().unwrap();
    for q in QUERIES {
        assert_eq!(
            snapshot
                .search(&sorted_by(
                    &query(q, 50),
                    "mtime",
                    siftwake::SortOrder::Desc
                ))
                .unwrap()
                .hits
                .len(),
            matching(&model, q).len().min(50)
        );
    }
    drop(snapshot);
    drop(reader);
    drop(db);
    let db = Database::open(&t.0).unwrap();
    assert!(db.stats().unwrap().word_index_bytes > 0 && db.stats().unwrap().order_index_bytes > 0);
    check(&db, &model, "reopened");
}

#[test]
fn unlisted_mtime_builds_only_the_word_dictionary() {
    let t = Temp::new();
    let mut db = open_order(&t.0, false);
    let mut model = Model::new();
    for round in 0..3 {
        write_round(&mut db, &mut model, round);
        db.flush().unwrap();
    }
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert!(
        db.stats().unwrap().word_index_bytes > 0,
        "the dictionary is built"
    );
    assert_eq!(
        db.stats().unwrap().order_index_bytes,
        0,
        "no order cache when unlisted"
    );
    assert!(cache_files(&t.0, ".order.idx").is_empty());
    assert!(!cache_files(&t.0, ".words.idx").is_empty());
    check_unlisted(&db, &model, "order off");
    drop(db);
    let db = open_order(&t.0, false);
    assert_eq!(db.stats().unwrap().order_index_bytes, 0);
    check_unlisted(&db, &model, "order off reopen");
}

#[test]
fn the_sorted_fields_list_can_change_between_opens() {
    let t = Temp::new();
    let mut model = Model::new();
    {
        let mut db = open_order(&t.0, false);
        for round in 0..3 {
            write_round(&mut db, &mut model, round);
            db.flush().unwrap();
        }
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        assert!(cache_files(&t.0, ".order.idx").is_empty());
    }
    // Listed later: maintenance builds the order for the existing runs.
    {
        let mut db = Database::open(&t.0).unwrap();
        // Before the build: ranked exhaustively, same pages.
        check(&db, &model, "listed, not built");
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        assert!(
            db.stats().unwrap().order_index_bytes > 0,
            "order built for existing runs"
        );
        check(&db, &model, "default open");
        assert!(!cache_files(&t.0, ".order.idx").is_empty());
    }
    // Unlisted again: refused, and maintenance removes the caches.
    let mut db = open_order(&t.0, false);
    check_unlisted(&db, &model, "unlisted before maintenance");
    for round in 3..6 {
        write_round(&mut db, &mut model, round);
        db.flush().unwrap();
    }
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert!(
        cache_files(&t.0, ".order.idx").is_empty(),
        "maintenance removes unlisted order caches"
    );
    check_unlisted(&db, &model, "unlisted after maintenance");
    drop(db);
    // Listed once more: correct at once, cached after maintenance.
    let mut db = Database::open(&t.0).unwrap();
    check(&db, &model, "relisted");
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert!(db.stats().unwrap().order_index_bytes > 0);
    check(&db, &model, "relisted and built");
}

#[test]
fn disabled_maintenance_writes_no_derived_caches() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    db.set_derived_indexes(false);
    let mut model = Model::new();
    for round in 0..3 {
        write_round(&mut db, &mut model, round);
        db.flush().unwrap();
    }
    db.maintain_idle().unwrap();
    assert_eq!(
        db.stats().unwrap().word_index_bytes + db.stats().unwrap().order_index_bytes,
        0
    );
    assert!(!fs::read_dir(&t.0).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_str()
            .is_some_and(|n| n.ends_with(".words.idx") || n.ends_with(".order.idx"))
    }));
    check(&db, &model, "disabled");
}

/// Key order with an exact count: the checked full path.
fn exact_count(q: &siftwake::Query) -> siftwake::Query {
    let mut q = q.clone();
    q.count = siftwake::Count::Exact;
    q
}

fn sorted_by(q: &siftwake::Query, field: &str, order: siftwake::SortOrder) -> siftwake::Query {
    let mut q = q.clone();
    q.sort = siftwake::Sort::field(field, order);
    q
}
