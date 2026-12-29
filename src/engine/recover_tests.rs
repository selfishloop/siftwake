//! Backups of an open database and recovery of a damaged one: every document
//! is there as it was, or it is reported; the source folder never changes.
use super::integrity_tests::{flip, key, put, tick};
use super::*;
use crate::durable::fault::{self, Kind as Fault};
use crate::model::StoredDocument;
use crate::reclaim::tests::Temp;
use crate::{CancelToken, Guard, recover};

type Model = BTreeMap<Key, StoredDocument>;

fn model(snapshot: &Snapshot) -> Model {
    let mut out = Model::new();
    snapshot
        .visit_keys(|key| {
            out.insert(key.clone(), snapshot.get(key)?.unwrap());
            Ok(())
        })
        .unwrap();
    out
}
fn content(dir: &Path) -> Model {
    let options = Options {
        check: crate::Check::Strict,
        ..Options::default()
    };
    let mut db = Database::open_with_options(dir, options).unwrap();
    let snapshot = db.snapshot_reader().unwrap().acquire().unwrap();
    model(&snapshot)
}
fn same(a: &Model, b: &Model) -> bool {
    a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| equal(v, w)))
}
fn equal(a: &StoredDocument, b: &StoredDocument) -> bool {
    a.version == b.version
        && serde_json::to_value(&a.document).unwrap() == serde_json::to_value(&b.document).unwrap()
}
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.file_name() != "LOCK")
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(e.path()).unwrap())
        })
        .collect()
}
fn delete(n: usize) -> Mutation {
    Mutation::Delete {
        key: key(n),
        guard: Guard::Any,
    }
}

/// Two runs: documents, then changed and deleted ones.
fn two_runs(dir: &Path) -> Model {
    let mut db = Database::open(dir).unwrap();
    db.commit((0..24).map(|n| put(n, 0)).collect::<Vec<_>>())
        .unwrap();
    db.flush().unwrap();
    db.commit(vec![put(1, 1), put(6, 1), put(30, 1), delete(2), delete(3)])
        .unwrap();
    db.flush().unwrap();
    tick(&mut db);
    assert_eq!(db.runs.len(), 2);
    let snapshot = db.snapshot_reader().unwrap().acquire().unwrap();
    model(&snapshot)
}

#[test]
fn a_backup_is_the_snapshot_while_writes_and_merges_go_on() {
    // Each commit a run, then the usual small commits in the log.
    for runs in [true, false] {
        let _runs = runs.then(super::streamed::RunCommits::new);
        let temp = Temp::new();
        let out = Temp::new();
        let mut db = Database::open(&temp.0).unwrap();
        let reader = db.snapshot_reader().unwrap();
        for round in 0..8 {
            db.commit(vec![
                put(round, round),
                put(round + 10, 0),
                delete(round + 20),
            ])
            .unwrap();
            let snapshot = reader.acquire().unwrap();
            let expected = model(&snapshot);
            let to = out.0.join(format!("backup/{round}"));
            let report = std::thread::scope(|scope| {
                let copy = scope.spawn(|| snapshot.backup(&to, None).unwrap());
                for n in 0..4 {
                    db.commit(vec![put(40 + n, round), delete(round + 10)])
                        .unwrap();
                    db.poll_maintenance(std::time::Duration::from_millis(5))
                        .unwrap();
                }
                copy.join().unwrap()
            });
            assert_eq!(report.documents, expected.len() as u64);
            assert_eq!(report.sequence, snapshot.sequence());
            assert!(same(&content(&to), &expected), "round {round} {runs}");
        }
        // The backup is a database: it takes writes.
        let mut copy = Database::open(out.0.join("backup/7")).unwrap();
        copy.commit(vec![put(99, 0)]).unwrap();
        assert!(copy.get(&key(99)).unwrap().is_some());
    }
}

#[test]
fn a_refused_backup_leaves_nothing_and_an_unpublished_one_does_not_open() {
    let temp = Temp::new();
    let out = Temp::new();
    two_runs(&temp.0);
    let mut db = Database::open(&temp.0).unwrap();
    let snapshot = db.snapshot_reader().unwrap().acquire().unwrap();
    let to = out.0.join("backup");

    assert!(matches!(
        snapshot.backup(temp.0.join("inside"), None),
        Err(Error::Invalid(_))
    ));
    assert!(!temp.0.join("inside").exists());
    assert!(matches!(
        snapshot.backup(&temp.0, None),
        Err(Error::Invalid(_))
    ));
    let token = CancelToken::new();
    token.cancel();
    assert!(matches!(
        snapshot.backup(&to, Some(&token)),
        Err(Error::Cancelled)
    ));
    assert!(!to.exists());
    std::fs::create_dir(&to).unwrap();
    std::fs::write(to.join("mine.txt"), "x").unwrap();
    assert!(matches!(snapshot.backup(&to, None), Err(Error::Invalid(_))));
    assert_eq!(std::fs::read(to.join("mine.txt")).unwrap(), b"x");
    std::fs::remove_file(to.join("mine.txt")).unwrap();

    // A write that fails at any point, then a full disk.
    let root = to.canonicalize().unwrap();
    for kind in [Fault::Write, Fault::Full] {
        fault::set(&root, kind, usize::MAX);
        snapshot.backup(&to, None).unwrap();
        let (_, points) = fault::clear(&root);
        assert!(points > 5, "{points}");
        for file in files(&to).keys() {
            std::fs::remove_file(to.join(file)).unwrap();
        }
        for at in 0..points {
            fault::set(&root, kind, at);
            let result = snapshot.backup(&to, None);
            fault::clear(&root);
            assert!(result.is_err(), "{at}");
            assert_eq!(files(&to).len(), 0, "{at}");
        }
    }

    // A copy cut short by a kill or a power loss has no publication.
    snapshot.backup(&to, None).unwrap();
    for file in files(&to).keys().filter(|f| f.ends_with(".ready")) {
        std::fs::remove_file(to.join(file)).unwrap();
    }
    assert!(matches!(Database::open(&to), Err(Error::Corrupt(_))));

    // A damaged source is refused; the database goes on.
    let source = db.runs[0].source.file(&temp.0);
    let slot = db.runs[0].index.find(&key(4)).unwrap().unwrap();
    let at = db.runs[0].index.stored(slot).unwrap().offset + 9;
    drop((snapshot, db));
    flip(&source, at);
    let mut db = Database::open(&temp.0).unwrap();
    let snapshot = db.snapshot_reader().unwrap().acquire().unwrap();
    let to = out.0.join("second");
    assert!(matches!(snapshot.backup(&to, None), Err(Error::Damaged(_))));
    assert!(!to.exists());
    db.commit(vec![put(50, 0)]).unwrap();
}

/// What a recovery may give: exact documents, and every other one reported.
fn check_recovery(dir: &Path, to: &Path, expected: &Model, what: &str) -> crate::RecoverReport {
    let before = files(dir);
    let report = recover(dir, to, None).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(files(dir) == before, "{what}: the source folder changed");
    let got = content(to);
    assert_eq!(report.documents, got.len() as u64, "{what}");
    assert_eq!(report.lost_documents, report.lost.len() as u64);
    let told = report.unnamed_damage > 0 || report.publication_lost;
    for (key, document) in expected {
        let lost = report.lost.contains(key);
        match got.get(key) {
            Some(g) => assert!(equal(g, document) && !lost || told, "{what}: {key:?}"),
            None => assert!(lost || told, "{what}: {key:?} is missing: {report:?}"),
        }
    }
    for key in got.keys() {
        assert!(expected.contains_key(key) || told, "{what}: {key:?}");
    }
    for key in &report.lost {
        assert!(expected.contains_key(key) || told, "{what}: {key:?}");
    }
    std::fs::remove_dir_all(to).unwrap();
    report
}

#[test]
fn damage_anywhere_loses_only_what_is_reported() {
    const PARTS: usize = 4;
    let run = |part: usize, broken_index: bool| {
        let temp = Temp::new();
        let out = Temp::new();
        let to = out.0.join("new");
        let expected = two_runs(&temp.0);
        assert!(check_recovery(&temp.0, &to, &expected, "sound").is_complete());
        if broken_index {
            for (name, bytes) in files(&temp.0) {
                if name.ends_with(".idx") {
                    flip(&temp.0.join(name), bytes.len() as u64 / 2);
                }
            }
        }
        let mut spots = Vec::new();
        for (name, bytes) in files(&temp.0) {
            if name.ends_with(".swdb") {
                // The heads of the files, then a sample of the rest.
                spots.extend((0..40).map(|at| (name.clone(), at)));
                spots.extend((40..bytes.len()).step_by(397).map(|at| (name.clone(), at)));
            }
        }
        spots.retain(|(name, at)| {
            *at < std::fs::metadata(temp.0.join(name)).unwrap().len() as usize
        });
        let (mut named, mut unnamed) = (0, 0);
        for (name, at) in spots.iter().skip(part).step_by(PARTS) {
            let what = format!("{name} byte {at}, broken index {broken_index}");
            flip(&temp.0.join(name), *at as u64);
            let report = check_recovery(&temp.0, &to, &expected, &what);
            named += report.lost_documents;
            unnamed += usize::from(report.unnamed_damage > 0);
            if !broken_index && name.starts_with("run-") {
                assert!(report.lost_documents <= 1, "{what}: {report:?}");
                assert_eq!(report.unnamed_damage, 0, "{what}: {report:?}");
            }
            flip(&temp.0.join(name), *at as u64);
        }
        (spots.len().div_ceil(PARTS), named, unnamed)
    };
    for broken_index in [false, true] {
        let found = std::thread::scope(|scope| {
            let parts = [0, 1, 2, 3].map(|n| scope.spawn(move || run(n, broken_index)));
            parts.map(|part| part.join().unwrap())
        });
        println!("broken index {broken_index}: (spots, named, unnamed) {found:?}");
        assert!(found.iter().map(|f| f.1).sum::<u64>() > 5);
    }
}

#[test]
fn whole_files_can_be_lost() {
    let temp = Temp::new();
    let out = Temp::new();
    let to = out.0.join("new");
    let expected = two_runs(&temp.0);
    let saved = files(&temp.0);
    let restore = || {
        for (name, bytes) in &saved {
            std::fs::write(temp.0.join(name), bytes).unwrap();
        }
    };
    for (name, bytes) in &saved {
        for how in ["missing", "half", "zeros"] {
            let path = temp.0.join(name);
            match how {
                "missing" => std::fs::remove_file(&path).unwrap(),
                "half" => std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap(),
                _ => std::fs::write(&path, vec![0; bytes.len()]).unwrap(),
            }
            let report = check_recovery(&temp.0, &to, &expected, &format!("{name} {how}"));
            assert_eq!(report.publication_lost, name.ends_with(".ready"));
            if name.ends_with(".ready") {
                // Every source is there: so is every document.
                assert_eq!((report.lost_documents, report.unnamed_damage), (0, 0));
                assert_eq!(report.documents, expected.len() as u64);
            }
            restore();
        }
    }
    assert!(matches!(
        recover(out.0.join("none"), &to, None),
        Err(Error::Io(_))
    ));
    std::fs::create_dir(out.0.join("empty")).unwrap();
    assert!(matches!(
        recover(out.0.join("empty"), &to, None),
        Err(Error::Invalid(_))
    ));
    assert!(!to.exists());
    let _open = Database::open(&temp.0).unwrap();
    assert!(matches!(recover(&temp.0, &to, None), Err(Error::Locked)));
}

/// The dictionary of a merged run: its documents cannot be read without it.
#[test]
fn a_damaged_dictionary_loses_its_documents_by_name() {
    let temp = Temp::new();
    let out = Temp::new();
    let to = out.0.join("new");
    let mut db = Database::open(&temp.0).unwrap();
    for part in 0..4 {
        let batch: Vec<_> = (part * 90..part * 90 + 90).map(|n| put(n, 0)).collect();
        db.commit(batch).unwrap();
    }
    db.maintain_idle().unwrap();
    let expected = model(&db.snapshot_reader().unwrap().acquire().unwrap());
    let path = (db.runs.iter())
        .map(|run| run.source.file(&temp.0))
        .find(|path| std::fs::read(path).unwrap().starts_with(format::MAGIC_V7))
        .expect("a run with a dictionary");
    drop(db);
    // The magic only: the dictionary behind it is still good.
    flip(&path, 7);
    let report = check_recovery(&temp.0, &to, &expected, "magic");
    assert!(report.is_complete(), "{report:?}");
    flip(&path, 7);
    // Another source with the same dictionary stands in for a damaged one.
    let twin = temp.0.join("run-0000000000ffffff.swdb");
    std::fs::copy(&path, &twin).unwrap();
    flip(&path, 40);
    let report = check_recovery(&temp.0, &to, &expected, "twin");
    assert!(report.is_complete(), "{report:?}");
    flip(&path, 40);
    std::fs::remove_file(&twin).unwrap();
    assert!(check_recovery(&temp.0, &to, &expected, "sound").is_complete());
    flip(&path, 40);
    let report = check_recovery(&temp.0, &to, &expected, "dictionary");
    println!("{} of {} lost", report.lost_documents, expected.len());
    assert!(report.lost_documents > 0 && report.unnamed_damage == 0);
    assert_eq!(
        report.documents + report.lost_documents,
        expected.len() as u64
    );
}

#[test]
fn commits_in_the_log_are_recovered() {
    let temp = Temp::new();
    let out = Temp::new();
    let to = out.0.join("new");
    let options = Options {
        ..Options::default()
    };
    let mut db = Database::open_with_options(&temp.0, options).unwrap();
    for n in 0..6 {
        db.commit(vec![put(n, 0), put(n + 10, 0), delete(n + 9)])
            .unwrap();
    }
    assert!(!db.light.is_empty());
    let expected = model(&db.snapshot_reader().unwrap().acquire().unwrap());
    let path = db.active.file(&temp.0);
    drop(db);
    assert!(check_recovery(&temp.0, &to, &expected, "sound").is_complete());
    let size = std::fs::metadata(&path).unwrap().len();
    let mut reported = 0;
    // The first byte of each commit says whether it is a checkpoint, which
    // recovery leaves out: damage there must be reported like any other.
    let mut file = crate::durable::File::open(&path).unwrap();
    let found = format::scan::scan(&mut file, size, true).unwrap().found;
    drop(file);
    let first = found.iter().filter(|f| f.tag == 0).step_by(2);
    let flags: Vec<_> = first.map(|f| f.offset - 10).collect();
    assert_eq!(flags.len(), 6);
    for at in (0..size).step_by(61).chain(flags) {
        flip(&path, at);
        let report = check_recovery(&temp.0, &to, &expected, &format!("log byte {at}"));
        reported += usize::from(!report.is_complete());
        flip(&path, at);
    }
    assert!(reported > 10);
    // A write cut short was never acknowledged.
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, [&bytes[..], &bytes[45..120]].concat()).unwrap();
    assert!(check_recovery(&temp.0, &to, &expected, "torn").is_complete());
}

/// A device error while reading the damaged folder never gives a wrong
/// document; one while writing leaves nothing behind.
#[test]
fn errors_of_the_disk_during_a_recovery() {
    let temp = Temp::new();
    let out = Temp::new();
    let to = out.0.join("new");
    let expected = two_runs(&temp.0);
    let (from, root) = (
        temp.0.canonicalize().unwrap(),
        out.0.canonicalize().unwrap().join("new"),
    );
    for (dir, kind) in [(&from, Fault::Read), (&root, Fault::Write)] {
        fault::set(dir, kind, usize::MAX);
        recover(&temp.0, &to, None).unwrap();
        let (_, points) = fault::clear(dir);
        std::fs::remove_dir_all(&to).unwrap();
        println!("{points} points");
        assert!(points > 3);
        for at in 0..points {
            fault::set(dir, kind, at);
            let result = recover(&temp.0, &to, None);
            fault::clear(dir);
            match result {
                Ok(report) => {
                    let got = content(&to);
                    let told = report.unnamed_damage > 0 || report.publication_lost;
                    for (key, document) in &expected {
                        let found = got.get(key).is_some_and(|g| equal(g, document));
                        assert!(found || told || report.lost.contains(key), "{at}: {key:?}");
                    }
                    std::fs::remove_dir_all(&to).unwrap();
                }
                Err(_) => assert!(!to.exists(), "{at}"),
            }
        }
    }
}

/// A merge that meets a damaged document leaves its run alone; the database
/// keeps serving everything else.
#[test]
fn a_damaged_document_does_not_stop_maintenance() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit((0..20).map(|n| put(n, 0)).collect::<Vec<_>>())
        .unwrap();
    db.flush().unwrap();
    let source = db.runs[0].source.clone();
    let slot = db.runs[0].index.find(&key(4)).unwrap().unwrap();
    let at = db.runs[0].index.stored(slot).unwrap().offset + 9;
    tick(&mut db);
    drop(db);
    flip(&source.file(&temp.0), at);
    let mut db = Database::open(&temp.0).unwrap();
    for part in 1..12 {
        let batch: Vec<_> = (part * 20..part * 20 + 20).map(|n| put(n, 0)).collect();
        db.commit(batch).unwrap();
        db.flush().unwrap();
        tick(&mut db);
    }
    assert_eq!(db.damaged_runs(), 1);
    assert!(db.runs.len() < 6, "{} runs", db.runs.len());
    assert!(db.runs.iter().any(|run| run.source == source));
    assert!(matches!(db.get(&key(4)), Err(Error::Damaged(_))));
    for n in (0..240).filter(|n| *n != 4) {
        assert!(db.get(&key(n)).unwrap().is_some(), "{n}");
    }
    // It checks every file and says what it found; the handle goes on.
    assert!(db.maintain_idle().is_err());
    db.commit(vec![put(4, 1)]).unwrap();
    tick(&mut db);
    assert_eq!(db.get(&key(4)).unwrap().unwrap().version, 13);
    assert_eq!(db.check_now().unwrap().damaged_documents, 0);
}

/// Damage in an index only: a merge steps back, and the next open builds the
/// index again from its sound source, so that maintenance goes on.
#[test]
fn a_damaged_index_met_by_a_merge_is_rebuilt_by_the_next_open() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    for part in 0..2 {
        let batch: Vec<_> = (part * 1500..(part + 1) * 1500)
            .map(|n| put(n, 0))
            .collect();
        db.commit(batch).unwrap();
    }
    db.check_runs(true).unwrap();
    let source = db.runs[0].source.clone();
    drop(db);
    let index = source.path(&temp.0, "idx");
    let seal = source.path(&temp.0, crate::segment::seal::SUFFIX);
    assert!(seal.exists());
    // Damaged while it is open: an open would build a small index again. A
    // writer from before the open keeps the index from denying writers.
    let writer = std::fs::OpenOptions::new()
        .write(true)
        .open(&index)
        .unwrap();
    let mut db = Database::open(&temp.0).unwrap();
    flip(&index, std::fs::metadata(&index).unwrap().len() / 2);
    let runs = db.runs.len();
    assert_eq!(runs, 2);
    assert!(db.start_compaction().unwrap());
    assert!(!db.wait_for_compaction().unwrap());
    assert_eq!((db.damaged_runs(), db.runs.len()), (1, runs));
    assert!(!seal.exists());
    drop((db, writer));
    let mut db = Database::open(&temp.0).unwrap();
    assert!(db.start_compaction().unwrap());
    db.wait_for_compaction().unwrap();
    assert_eq!((db.damaged_runs(), db.runs.len()), (0, runs - 1));
    assert_eq!(db.stats().unwrap().documents, 3000);
}

/// Maintenance checks the runs without a seal side by side: damage in any one
/// of them is reported, and the sound ones are sealed. A sealed run was
/// checked before; damage it gets later is found by the full check.
/// Not on Windows: there an open database lets nobody change its documents,
/// so the test could not damage them.
#[cfg(not(windows))]
#[test]
fn maintenance_reports_damage_in_any_new_run() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.set_derived_indexes(false);
    // Each run a fifth of the one before: none is merged.
    let mut from = 0;
    for count in [1500, 300, 60, 12, 2] {
        db.commit((from..from + count).map(|n| put(n, 0)).collect::<Vec<_>>())
            .unwrap();
        db.flush().unwrap();
        from += count;
    }
    db.maintain_idle().unwrap();
    assert_eq!(db.runs.len(), 5);
    let paths: Vec<_> = (db.runs.iter())
        .map(|run| run.source.file(&temp.0))
        .collect();
    let seals: Vec<_> = (db.runs.iter())
        .map(|run| run.source.path(&temp.0, crate::segment::seal::SUFFIX))
        .collect();
    for damaged in 0..5 {
        let sound = std::fs::read(&paths[damaged]).unwrap();
        for seal in &seals {
            let _ = std::fs::remove_file(seal);
        }
        flip(&paths[damaged], sound.len() as u64 / 2);
        assert!(
            matches!(db.maintain_idle(), Err(Error::Corrupt(_))),
            "{damaged}"
        );
        for (n, seal) in seals.iter().enumerate() {
            assert!(n == damaged || seal.exists(), "{damaged}: {n}");
        }
        assert!(!seals[damaged].exists());
        flip(&paths[damaged], sound.len() as u64 / 2);
        db.maintain_idle().unwrap();
        assert!(seals[damaged].exists());

        flip(&paths[damaged], sound.len() as u64 / 2);
        db.maintain_idle().unwrap();
        assert!(matches!(db.check_integrity(), Err(Error::Corrupt(_))));
        flip(&paths[damaged], sound.len() as u64 / 2);
        db.check_integrity().unwrap();
    }
    let len = std::fs::metadata(&paths[0]).unwrap().len();
    flip(&paths[0], len / 2);
    assert!(db.check_now().unwrap().damaged_documents > 0);
}
