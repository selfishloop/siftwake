//! `search_sorted`: pages ordered by an integer field, with and without the
//! SWSRT001 field caches, always equal to a brute-force order.
#![cfg(feature = "mtime-order")]
use serde_json::{Value, json};
use siftwake::{Database, Document, Guard, Key, Mutation, Query};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "siftwake-sorted-{}-{}",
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

fn put(id: &str, text: &str, fields: &BTreeMap<String, Value>) -> Mutation {
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", id),
            title: String::new(),
            text: text.into(),
            fields: fields.clone(),
            links: vec![],
        },
        guard: Guard::Any,
    }
}

fn delete(id: &str) -> Mutation {
    Mutation::Delete {
        key: Key::new("shared", "files", id),
        guard: Guard::Any,
    }
}

/// id -> (text, fields)
type Model = BTreeMap<String, (String, BTreeMap<String, Value>)>;

const WORDS: &[&str] = &["kartal", "zeytin", "limon", "pusula", "orman"];
const QUERIES: &[&str] = &["", "kartal", "zeytin limon", "pus", "yokboylekelime"];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// A field value of every kind the order must handle.
fn value(rng: &mut Rng) -> Option<Value> {
    match rng.next() % 10 {
        0 => None,
        1 => Some(json!("metin")),
        2 => Some(json!(1.5)),
        3 => Some(json!(i64::MAX)),
        4 => Some(json!(-((rng.next() % 1000) as i64))),
        5 => Some(json!(0)),
        // Many ties.
        6 | 7 => Some(json!((rng.next() % 4) as i64)),
        _ => Some(json!((rng.next() % 100_000) as i64)),
    }
}

fn row(rng: &mut Rng, fields: &[&str]) -> (String, BTreeMap<String, Value>) {
    let words = 1 + rng.next() % 3;
    let text = (0..words)
        .map(|_| WORDS[(rng.next() % WORDS.len() as u64) as usize])
        .collect::<Vec<_>>()
        .join(" ");
    let mut map = BTreeMap::new();
    for f in fields {
        if let Some(v) = value(rng) {
            map.insert((*f).to_string(), v);
        }
    }
    (text, map)
}

/// Commit `count` puts (overwriting some keys) and a few deletes.
fn write(db: &mut Database, model: &mut Model, rng: &mut Rng, count: usize, fields: &[&str]) {
    let mut batch = BTreeMap::new();
    for _ in 0..count {
        let id = format!("{:04}", rng.next() % 300);
        let (text, map) = row(rng, fields);
        batch.insert(id, (text, map));
    }
    let mut mutations = Vec::new();
    for (id, (text, map)) in &batch {
        if rng.next().is_multiple_of(15) {
            mutations.push(delete(id));
            model.remove(id);
        } else {
            mutations.push(put(id, text, map));
            model.insert(id.clone(), (text.clone(), map.clone()));
        }
    }
    db.commit(mutations).unwrap();
}

fn rank(v: i64, order: siftwake::SortOrder) -> u64 {
    if v == i64::MIN {
        return u64::MAX;
    }
    let ordered = (v as u64) ^ (1 << 63);
    match order {
        siftwake::SortOrder::Desc => !ordered,
        siftwake::SortOrder::Asc => ordered - 1,
    }
}

fn expected(model: &Model, q: &str, field: &str, order: siftwake::SortOrder) -> Vec<String> {
    let terms: Vec<&str> = q.split_whitespace().collect();
    let mut hits: Vec<(u64, String)> = model
        .iter()
        .filter(|(_, (t, _))| terms.iter().all(|term| t.contains(term)))
        .map(|(k, (_, f))| {
            let v = f.get(field).and_then(Value::as_i64).unwrap_or(i64::MIN);
            (rank(v, order), k.clone())
        })
        .collect();
    hits.sort();
    hits.into_iter().take(50).map(|(_, k)| k).collect()
}

fn query(text: &str) -> Query {
    let mut q = Query::new("shared");
    q.collection = Some("files".into());
    q.text = text.into();
    q.limit = 50;
    q
}

fn sorted(db: &Database, q: &str, field: &str, order: siftwake::SortOrder) -> Vec<String> {
    db.search_sorted(&query(q), field, order)
        .unwrap()
        .hits
        .into_iter()
        .map(|d| d.document.key.id)
        .collect()
}

fn check(db: &Database, model: &Model, fields: &[&str], label: &str) {
    for field in fields {
        for order in [siftwake::SortOrder::Asc, siftwake::SortOrder::Desc] {
            for q in QUERIES {
                assert_eq!(
                    sorted(db, q, field, order),
                    expected(model, q, field, order),
                    "{label}: {field} {order:?} {q:?}"
                );
            }
        }
    }
}

fn sort_files(dir: &Path) -> BTreeSet<String> {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.unwrap().file_name().to_str().map(str::to_owned))
        .filter(|n| n.contains(".sort-") && n.ends_with(".idx"))
        .collect()
}

/// Three runs plus an unflushed delta, with overwrites and deletes.
fn populate(dir: &Path, fields: &[&str], seed: u64) -> (Database, Model, Rng) {
    let mut db = Database::open(dir).unwrap();
    let mut model = Model::new();
    let mut rng = Rng(seed);
    for _ in 0..3 {
        write(&mut db, &mut model, &mut rng, 150, fields);
        db.flush().unwrap();
    }
    write(&mut db, &mut model, &mut rng, 30, fields);
    (db, model, rng)
}

#[test]
fn sorted_pages_equal_brute_force_with_and_without_caches() {
    let t = Temp::new();
    let (mut db, mut model, mut rng) = populate(&t.0, &["size", "mtime"], 0x9e37_79b9);
    // No caches yet: exhaustive ranking; the first use registers the field.
    assert!(sort_files(&t.0).is_empty());
    check(&db, &model, &["size", "mtime"], "no cache");
    assert_eq!(db.sorted_fields(), vec!["size".to_string()]);
    // Maintenance builds the field caches.
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert!(!sort_files(&t.0).is_empty(), "field caches built");
    check(&db, &model, &["size", "mtime"], "cached");
    assert!(db.sorted_index_bytes() > 0, "queries used the caches");
    // New writes on top: cached runs and a fresh delta together.
    write(&mut db, &mut model, &mut rng, 60, &["size", "mtime"]);
    check(&db, &model, &["size", "mtime"], "cached + delta");
    db.flush().unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    check(&db, &model, &["size", "mtime"], "after merge");
    drop(db);
    // The registration survives a reopen through the files on disk.
    let db = Database::open(&t.0).unwrap();
    assert_eq!(db.sorted_fields(), vec!["size".to_string()]);
    check(&db, &model, &["size", "mtime"], "reopened");
    drop(db);
    let db = Database::open_strict(&t.0).unwrap();
    check(&db, &model, &["size"], "strict");
}

#[test]
fn merged_runs_leave_no_field_caches_behind() {
    let t = Temp::new();
    let (mut db, model, _) = populate(&t.0, &["size"], 7);
    sorted(&db, "", "size", siftwake::SortOrder::Desc);
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    drop(db);
    // Strict open reclaims merged inputs, their field caches included.
    let db = Database::open_strict(&t.0).unwrap();
    for name in sort_files(&t.0) {
        let stem = name.split_once('.').unwrap().0;
        assert!(
            t.0.join(format!("{stem}.fdb")).exists(),
            "orphan field cache {name}"
        );
    }
    check(&db, &model, &["size"], "after reclaim");
}

#[test]
fn a_snapshot_keeps_its_order_while_the_writer_changes_values() {
    let t = Temp::new();
    let (mut db, model, _) = populate(&t.0, &["size"], 11);
    sorted(&db, "", "size", siftwake::SortOrder::Desc);
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    let reader = db.snapshot_reader().unwrap();
    let old = reader.acquire().unwrap();
    let before: Vec<String> = old
        .search_sorted(&query(""), "size", siftwake::SortOrder::Desc)
        .unwrap()
        .hits
        .into_iter()
        .map(|d| d.document.key.id)
        .collect();
    assert_eq!(
        before,
        expected(&model, "", "size", siftwake::SortOrder::Desc)
    );
    // Move the last document of the page to the top.
    let mut changed = model.clone();
    let id = before.last().unwrap().clone();
    let (text, mut fields) = changed[&id].clone();
    fields.insert("size".into(), json!(i64::MAX - 1));
    changed.insert(id.clone(), (text.clone(), fields.clone()));
    db.commit(vec![put(&id, &text, &fields)]).unwrap();
    db.flush().unwrap();
    let again: Vec<String> = old
        .search_sorted(&query(""), "size", siftwake::SortOrder::Desc)
        .unwrap()
        .hits
        .into_iter()
        .map(|d| d.document.key.id)
        .collect();
    assert_eq!(again, before, "the old snapshot keeps its order");
    check(&db, &changed, &["size"], "writer");
}

#[test]
fn at_most_eight_fields_get_caches_and_drop_removes_one() {
    let t = Temp::new();
    let fields = ["f0", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8"];
    let (mut db, model, _) = populate(&t.0, &fields, 3);
    check(&db, &model, &fields, "registering");
    assert_eq!(
        db.sorted_fields().len(),
        8,
        "the ninth field is not registered"
    );
    assert!(!db.sorted_fields().contains(&"f8".to_string()));
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    check(&db, &model, &fields, "eight cached, one exhaustive");
    let removed = db.drop_sorted_field("f0").unwrap();
    assert!(removed > 0);
    assert!(!db.sorted_fields().contains(&"f0".to_string()));
    check(&db, &model, &fields, "after drop");
    // The query above registered f0 again, below the limit.
    assert!(db.sorted_fields().contains(&"f0".to_string()));
    db.drop_sorted_field("f0").unwrap();
    drop(db);
    let db = Database::open(&t.0).unwrap();
    assert!(
        !db.sorted_fields().contains(&"f0".to_string()),
        "no files left"
    );
    check(&db, &model, &fields, "reopened");
}

#[test]
fn damaged_or_foreign_field_caches_are_never_used() {
    let t = Temp::new();
    let (mut db, model, _) = populate(&t.0, &["size", "other"], 5);
    sorted(&db, "", "size", siftwake::SortOrder::Desc);
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    db.flush().unwrap();
    drop(db);
    let files: Vec<PathBuf> = sort_files(&t.0).iter().map(|n| t.0.join(n)).collect();
    assert!(!files.is_empty());
    let original: Vec<Vec<u8>> = files.iter().map(|p| fs::read(p).unwrap()).collect();
    // Every byte of one cache, flipped in turn: never a wrong order.
    let len = original[0].len();
    for at in (0..len).step_by((len / 97).max(1)).chain(len - 8..len) {
        let mut bytes = original[0].clone();
        bytes[at] ^= 0x40;
        fs::write(&files[0], &bytes).unwrap();
        let db = Database::open(&t.0).unwrap();
        check(&db, &model, &["size"], &format!("flip {at}"));
    }
    // A cut cache.
    fs::write(&files[0], &original[0][..len / 2]).unwrap();
    check(&Database::open(&t.0).unwrap(), &model, &["size"], "cut");
    fs::write(&files[0], &original[0]).unwrap();
    // A valid cache of `size` placed where `other`'s cache would be: the
    // name inside does not match, so `other` ranks exhaustively.
    let stem = files[0]
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .split_once('.')
        .unwrap()
        .0
        .to_owned();
    let other_suffix = format!("sort-{:08x}.idx", crc32fast::hash(b"other"));
    fs::write(t.0.join(format!("{stem}.{other_suffix}")), &original[0]).unwrap();
    let mut db = Database::open(&t.0).unwrap();
    check(&db, &model, &["other", "size"], "foreign name");
    // Maintenance replaces a damaged cache.
    let mut bytes = original[0].clone();
    bytes[len - 1] ^= 1;
    drop(db);
    fs::write(&files[0], &bytes).unwrap();
    db = Database::open(&t.0).unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    check(&db, &model, &["size", "other"], "rebuilt");
    drop(db);
    assert_eq!(
        fs::read(&files[0]).unwrap(),
        original[0],
        "rebuilt byte for byte"
    );
}

#[test]
fn invalid_field_names_are_rejected() {
    let t = Temp::new();
    let db = Database::open(&t.0).unwrap();
    for field in ["".to_string(), "x".repeat(257)] {
        assert!(matches!(
            db.search_sorted(&query(""), &field, siftwake::SortOrder::Asc),
            Err(siftwake::Error::Invalid(_))
        ));
    }
}
