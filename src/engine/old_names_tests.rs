//! Databases of releases before 0.4.1, whose document files end in `.fdb`,
//! while this release adds `.swdb` files beside them.
use crate::reclaim::tests::Temp;
use crate::{Check, Database, Document, Error, Guard, Key, Mutation, Options, StoredDocument};
use std::collections::BTreeMap;
use std::path::Path;

fn old() -> Temp {
    let temp = Temp::new();
    std::fs::create_dir_all(&temp.0).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v0.4.0");
    for entry in std::fs::read_dir(fixture).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, temp.0.join(path.file_name().unwrap())).unwrap();
    }
    temp
}
fn put(n: usize) -> Mutation {
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "yeni", &format!("{n:04}")),
            title: String::new(),
            text: format!("uzantı {n}"),
            fields: BTreeMap::new(),
            links: Vec::new(),
        },
        guard: Guard::Any,
    }
}
fn names(dir: &Path, suffix: &str) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(suffix))
        .collect();
    names.sort();
    names
}
fn open(dir: &Path, check: Check) -> crate::Result<Database> {
    Database::open_with_options(
        dir,
        Options {
            check,
            ..Options::default()
        },
    )
}
type Content = BTreeMap<Key, StoredDocument>;
fn content(db: &Database) -> Content {
    let keys = (db.shadow.iter().cloned())
        .chain((db.runs.iter()).flat_map(|run| {
            (0..run.index.len() as u32).map(|slot| run.index.stored(slot).unwrap().key)
        }))
        .collect::<std::collections::BTreeSet<_>>();
    keys.into_iter()
        .filter_map(|key| db.get(&key).unwrap().map(|stored| (key, stored)))
        .collect()
}
fn same(a: &Content, b: &Content) -> bool {
    let plain = |content: &Content| -> Vec<_> {
        (content.values())
            .map(|s| (s.version, serde_json::to_value(&s.document).unwrap()))
            .collect()
    };
    plain(a) == plain(b)
}
/// Old runs, a new run beside them and a commit in the new log.
fn mixed() -> (Temp, Content) {
    let temp = old();
    let mut db = Database::open(&temp.0).unwrap();
    let before = content(&db);
    db.commit((0..200).map(put).collect::<Vec<_>>()).unwrap();
    db.commit([put(500)]).unwrap();
    let after = content(&db);
    assert!(before.len() > 20 && after.len() == before.len() + 201);
    assert!(db.runs.iter().any(|r| r.source.fdb) && db.runs.iter().any(|r| !r.source.fdb));
    assert!(!db.active.fdb);
    (temp, after)
}

#[test]
fn old_and_new_files_are_read_together_until_a_merge() {
    let (temp, expected) = mixed();
    assert!(!names(&temp.0, ".fdb").is_empty() && !names(&temp.0, ".swdb").is_empty());
    for check in [Check::Sealed, Check::Strict] {
        let db = open(&temp.0, check).unwrap();
        assert!(same(&content(&db), &expected));
        db.check_integrity().unwrap();
    }
    assert_eq!(crate::storage_format(&temp.0).unwrap(), 3);
    let mut db = Database::open(&temp.0).unwrap();
    db.merge_all().unwrap();
    assert!(same(&content(&db), &expected));
    drop(db);
    assert_eq!(names(&temp.0, ".fdb"), Vec::<String>::new());
    let db = open(&temp.0, Check::Strict).unwrap();
    assert!(same(&content(&db), &expected));
}

/// Small commits go on in the old log, which a flush replaces.
#[test]
fn the_old_log_takes_commits_until_a_flush() {
    let temp = old();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit([put(1)]).unwrap();
    assert!(db.active.fdb);
    assert!(names(&temp.0, ".swdb").is_empty());
    let expected = content(&db);
    drop(db);
    let mut db = Database::open(&temp.0).unwrap();
    assert!(same(&content(&db), &expected));
    db.flush().unwrap();
    assert!(!db.active.fdb);
    assert!(same(&content(&db), &expected));
    drop(db);
    assert!(same(&content(&Database::open(&temp.0).unwrap()), &expected));
}

#[test]
fn a_backup_and_a_recovery_take_both() {
    let (temp, expected) = mixed();
    let out = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let snapshot = db.snapshot_reader().unwrap().acquire().unwrap();
    snapshot.backup(out.0.join("backup"), None).unwrap();
    drop((snapshot, db));
    let copy = open(&out.0.join("backup"), Check::Strict).unwrap();
    assert!(same(&content(&copy), &expected));
    // With the publication, then from the files alone.
    for (name, lost) in [("listed", false), ("found", true)] {
        if lost {
            for ready in names(&temp.0, ".ready") {
                std::fs::remove_file(temp.0.join(ready)).unwrap();
            }
        }
        let report = crate::recover(&temp.0, out.0.join(name), None).unwrap();
        assert_eq!(report.publication_lost, lost);
        assert_eq!(report.lost_documents, 0);
        let db = open(&out.0.join(name), Check::Strict).unwrap();
        assert!(same(&content(&db), &expected), "{name}");
    }
}

/// A damaged or missing file of either name is an error, and never another
/// file in its place.
#[test]
fn damage_in_either_file_is_found() {
    for suffix in [".fdb", ".swdb"] {
        let (temp, _) = mixed();
        let run = (names(&temp.0, suffix).into_iter())
            .find(|n| n.starts_with("run-"))
            .unwrap();
        let path = temp.0.join(run);
        let good = std::fs::read(&path).unwrap();
        let mut bad = good.clone();
        bad[good.len() / 2] ^= 1;
        std::fs::write(&path, &bad).unwrap();
        assert!(open(&temp.0, Check::Strict).is_err(), "{suffix}");
        std::fs::remove_file(&path).unwrap();
        for check in [Check::Sealed, Check::Strict] {
            assert!(open(&temp.0, check).is_err(), "{suffix}");
        }
        // Under the other name it is not the published file.
        let other = if suffix == ".fdb" { "swdb" } else { "fdb" };
        std::fs::write(path.with_extension(other), &good).unwrap();
        let error = open(&temp.0, Check::Strict).err().unwrap();
        assert!(matches!(error, Error::Io(_)), "{error:?}");
        std::fs::write(&path, &good).unwrap();
        open(&temp.0, Check::Strict).unwrap();
    }
}
