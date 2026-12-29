//! `Sort::Field`: pages ordered by an integer field listed in
//! `Options::sorted_fields`, with and without the order caches, always equal
//! to a brute-force order.
use serde_json::{Value, json};
#[allow(unused_imports)]
use siftwake::diag::*;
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
    db.search(&sorted_by(&query(q), field, order))
        .unwrap()
        .hits
        .into_iter()
        .map(|d| d.key.id)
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

fn open(dir: &Path, fields: &[&str]) -> siftwake::Result<Database> {
    Database::open_with_options(
        dir,
        siftwake::Options {
            sorted_fields: fields.iter().map(|f| f.to_string()).collect(),
            ..Default::default()
        },
    )
}

/// Three runs plus an unflushed delta, with overwrites and deletes; the
/// fields are listed in `Options::sorted_fields`.
fn populate(dir: &Path, fields: &[&str], seed: u64) -> (Database, Model, Rng) {
    let mut db = open(dir, fields).unwrap();
    let mut model = Model::new();
    let mut rng = Rng(seed);
    for _ in 0..3 {
        write(&mut db, &mut model, &mut rng, 150, fields);
        db.flush().unwrap();
    }
    write(&mut db, &mut model, &mut rng, 30, fields);
    (db, model, rng)
}

fn unlisted(db: &Database, field: &str) -> bool {
    matches!(
        db.search(&sorted_by(&query(""), field, siftwake::SortOrder::Desc)),
        Err(siftwake::Error::Invalid(_))
    )
}

#[test]
fn sorted_pages_equal_brute_force_with_and_without_caches() {
    let t = Temp::new();
    let (mut db, mut model, mut rng) = populate(&t.0, &["size", "mtime"], 0x9e37_79b9);
    assert_eq!(db.sorted_fields(), ["size", "mtime"]);
    // Listed, not built yet: exhaustive ranking, same pages.
    assert!(sort_files(&t.0).is_empty());
    check(&db, &model, &["size", "mtime"], "no cache");
    // Maintenance builds the field caches.
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert!(!sort_files(&t.0).is_empty(), "field caches built");
    check(&db, &model, &["size", "mtime"], "cached");
    assert!(
        db.stats().unwrap().sorted_index_bytes > 0,
        "queries used the caches"
    );
    // New writes on top: cached runs and a fresh delta together.
    write(&mut db, &mut model, &mut rng, 60, &["size", "mtime"]);
    check(&db, &model, &["size", "mtime"], "cached + delta");
    db.flush().unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    check(&db, &model, &["size", "mtime"], "after merge");
    // Fields not listed are refused, with or without values.
    assert!(unlisted(&db, "other"));
    drop(db);
    let db = open(&t.0, &["size", "mtime"]).unwrap();
    check(&db, &model, &["size", "mtime"], "reopened");
    drop(db);
    let db = Database::open_with_options(
        &t.0,
        siftwake::Options {
            check: siftwake::Check::Strict,
            ..siftwake::Options {
                sorted_fields: vec!["size".into()],
                ..Default::default()
            }
        },
    )
    .unwrap();
    check(&db, &model, &["size"], "strict");
    assert!(unlisted(&db, "mtime"));
}

#[test]
fn merged_runs_leave_no_field_caches_behind() {
    let t = Temp::new();
    let (mut db, model, _) = populate(&t.0, &["size"], 7);
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    drop(db);
    // Strict open reclaims merged inputs, their field caches included.
    let db = Database::open_with_options(
        &t.0,
        siftwake::Options {
            check: siftwake::Check::Strict,
            ..siftwake::Options {
                sorted_fields: vec!["size".into()],
                ..Default::default()
            }
        },
    )
    .unwrap();
    for name in sort_files(&t.0) {
        let stem = name.split_once('.').unwrap().0;
        assert!(
            t.0.join(format!("{stem}.swdb")).exists(),
            "orphan field cache {name}"
        );
    }
    check(&db, &model, &["size"], "after reclaim");
}

#[test]
fn a_snapshot_keeps_its_order_while_the_writer_changes_values() {
    let t = Temp::new();
    let (mut db, model, _) = populate(&t.0, &["size"], 11);
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    let reader = db.snapshot_reader().unwrap();
    let old = reader.acquire().unwrap();
    let before: Vec<String> = old
        .search(&sorted_by(&query(""), "size", siftwake::SortOrder::Desc))
        .unwrap()
        .hits
        .into_iter()
        .map(|d| d.key.id)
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
        .search(&sorted_by(&query(""), "size", siftwake::SortOrder::Desc))
        .unwrap()
        .hits
        .into_iter()
        .map(|d| d.key.id)
        .collect();
    assert_eq!(again, before, "the old snapshot keeps its order");
    check(&db, &changed, &["size"], "writer");
}

#[test]
fn eight_fields_and_a_field_taken_off_the_list() {
    let t = Temp::new();
    let fields = ["f0", "f1", "f2", "f3", "f4", "f5", "f6", "f7"];
    let (mut db, model, _) = populate(&t.0, &fields, 3);
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    check(&db, &model, &fields, "eight cached");
    let suffix = |f: &str| format!("sort-{:08x}.idx", crc32fast::hash(f.as_bytes()));
    let count = |f: &str| {
        sort_files(&t.0)
            .iter()
            .filter(|n| n.ends_with(&suffix(f)))
            .count()
    };
    assert!(count("f0") > 0);
    drop(db);
    // f0 off the list: refused at once, its caches go with maintenance.
    let mut db = open(&t.0, &fields[1..]).unwrap();
    assert!(unlisted(&db, "f0"));
    check(&db, &model, &fields[1..], "f0 unlisted");
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert_eq!(count("f0"), 0, "maintenance removes unlisted caches");
    assert!(count("f1") > 0, "listed caches stay");
    check(&db, &model, &fields[1..], "after removal");
    drop(db);
    // Listed again: correct at once, cached after maintenance.
    let mut db = open(&t.0, &fields).unwrap();
    check(&db, &model, &fields, "relisted");
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert!(count("f0") > 0);
    check(&db, &model, &fields, "relisted and built");
}

#[test]
fn damaged_or_foreign_field_caches_are_never_used() {
    let t = Temp::new();
    let (mut db, model, _) = populate(&t.0, &["size", "other"], 5);
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    db.flush().unwrap();
    drop(db);
    let size_suffix = format!("sort-{:08x}.idx", crc32fast::hash(b"size"));
    let files: Vec<PathBuf> = sort_files(&t.0)
        .iter()
        .filter(|n| n.ends_with(&size_suffix))
        .map(|n| t.0.join(n))
        .collect();
    assert!(!files.is_empty());
    let original: Vec<Vec<u8>> = files.iter().map(|p| fs::read(p).unwrap()).collect();
    let reopen = || open(&t.0, &["size", "other"]).unwrap();
    // Bytes of one cache, flipped in turn: never a wrong order.
    let len = original[0].len();
    for at in (0..len).step_by((len / 97).max(1)).chain(len - 8..len) {
        let mut bytes = original[0].clone();
        bytes[at] ^= 0x40;
        fs::write(&files[0], &bytes).unwrap();
        check(&reopen(), &model, &["size"], &format!("flip {at}"));
    }
    // A cut cache.
    fs::write(&files[0], &original[0][..len / 2]).unwrap();
    check(&reopen(), &model, &["size"], "cut");
    fs::write(&files[0], &original[0]).unwrap();
    // A valid cache of `size` placed where the cache of `other` is: the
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
    let mut db = reopen();
    check(&db, &model, &["other", "size"], "foreign name");
    // Maintenance replaces a damaged cache.
    let mut bytes = original[0].clone();
    bytes[len - 1] ^= 1;
    drop(db);
    fs::write(&files[0], &bytes).unwrap();
    db = reopen();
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
fn invalid_lists_and_field_queries_are_rejected() {
    let t = Temp::new();
    let nine: Vec<String> = (0..9).map(|n| format!("f{n}")).collect();
    let long = "x".repeat(257);
    for list in [
        nine.iter().map(String::as_str).collect::<Vec<_>>(),
        vec![""],
        vec![long.as_str()],
        vec!["size", "mtime", "size"],
    ] {
        assert!(
            matches!(open(&t.0, &list), Err(siftwake::Error::Invalid(_))),
            "{list:?}"
        );
    }
    let longest = "x".repeat(256);
    let db = open(&t.0, &["size", longest.as_str()]).unwrap();
    assert!(
        db.search(&sorted_by(&query(""), &longest, siftwake::SortOrder::Asc))
            .is_ok()
    );
    for field in ["", "x", "Size"] {
        assert!(unlisted(&db, field), "{field:?}");
    }
    // Field order: Count::Fast only, offset 0, limit 1..200.
    let mut q = sorted_by(&query(""), "size", siftwake::SortOrder::Asc);
    q.count = siftwake::Count::Exact;
    assert!(matches!(db.search(&q), Err(siftwake::Error::Invalid(_))));
    let mut q = sorted_by(&query(""), "size", siftwake::SortOrder::Asc);
    q.offset = 1;
    assert!(matches!(db.search(&q), Err(siftwake::Error::Invalid(_))));
    q.offset = 0;
    q.limit = 201;
    assert!(matches!(db.search(&q), Err(siftwake::Error::Invalid(_))));
}

fn sorted_by(q: &siftwake::Query, field: &str, order: siftwake::SortOrder) -> siftwake::Query {
    let mut q = q.clone();
    q.sort = siftwake::Sort::field(field, order);
    q
}

/// Every document has its own `size`, so a range over it is one posting per
/// document. The set made of them once must answer like the documents do:
/// first pages, totals and orders, with updates and deletions in newer runs.
#[test]
fn ranges_over_many_different_values_match_every_document() {
    use siftwake::{Match, Options, Range, Sort, SortOrder};
    let open = |path: &Path| {
        let options = Options {
            sorted_fields: vec!["size".into()],
            ..Options::default()
        };
        Database::open_with_options(path, options).unwrap()
    };
    const N: i64 = 12_000;
    let t = Temp::new();
    let mut db = open(&t.0);
    let mut model = BTreeMap::<String, (String, i64)>::new();
    let write = |db: &mut Database, model: &mut BTreeMap<_, _>, ids: Vec<i64>, round: i64| {
        let mut changes = vec![];
        for id in ids {
            let name = format!("{id:06}");
            if round > 0 && id % 5 == 0 {
                changes.push(delete(&name));
                model.remove(&name);
                continue;
            }
            // Spread over the ids, different for each document.
            let size = (id * 7919 + round * 31) % N * 10 + round;
            let text = match id % 100 {
                0..50 => "ortak yarisi",
                50..53 => "ortak seyrek",
                _ => "ortak",
            };
            changes.push(put(
                &name,
                text,
                &BTreeMap::from([("size".into(), json!(size))]),
            ));
            model.insert(name, (text.to_string(), size));
        }
        for part in changes.chunks(4000) {
            db.commit(part.to_vec()).unwrap();
        }
    };
    write(&mut db, &mut model, (0..N).collect(), 0);
    let check = |db: &Database, model: &BTreeMap<String, (String, i64)>| {
        for (min, max) in [
            (0, i64::MAX),
            (N * 5, i64::MAX),
            (N, N * 9),
            (N * 3, N * 3 + 200),
            (N * 20, N * 30),
        ] {
            for (word, matching) in [
                ("", Match::Word),
                ("ortak", Match::Word),
                ("yarisi", Match::Word),
                ("seyrek", Match::Prefix),
                ("eyre", Match::Substring),
            ] {
                let mut want: Vec<_> = model
                    .iter()
                    .filter(|(_, (text, size))| text.contains(word) && (min..=max).contains(size))
                    .map(|(id, (_, size))| (*size, id.clone()))
                    .collect();
                want.sort_by(|a, b| a.1.cmp(&b.1));
                let mut q = Query::new("shared");
                q.text = word.into();
                q.matching = matching;
                q.limit = 40;
                q.ranges.push(Range {
                    field: "size".into(),
                    min,
                    max,
                });
                let ids = |q: &Query| -> (Vec<String>, usize) {
                    let page = db.search(q).unwrap();
                    let ids = page.hits.iter().map(|h| h.key.id.clone()).collect();
                    (ids, page.total.count())
                };
                let first = |w: &[(i64, String)]| -> Vec<String> {
                    w.iter().take(40).map(|w| w.1.clone()).collect()
                };
                let context = format!("{word:?} {matching:?} {min}..{max}");
                assert_eq!(ids(&q).0, first(&want), "{context}");
                q.offset = 4100;
                let far: Vec<_> = want.iter().skip(4100).cloned().collect();
                assert_eq!(ids(&q).0, first(&far), "{context}");
                q.offset = 0;
                q.count = siftwake::Count::Exact;
                assert_eq!(ids(&q), (first(&want), want.len()), "{context}");
                q.count = siftwake::Count::Fast;
                q.sort = Sort::field("size", SortOrder::Desc);
                want.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
                assert_eq!(ids(&q).0, first(&want), "{context}");
            }
        }
    };
    check(&db, &model);
    write(&mut db, &mut model, (0..N).step_by(3).collect(), 1);
    check(&db, &model);
    db.maintain_idle().unwrap();
    check(&db, &model);
    drop(db);
    check(&open(&t.0), &model);
}
