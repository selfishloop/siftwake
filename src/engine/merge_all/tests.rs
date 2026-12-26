use super::*;
use crate::{Count, Document, Guard, Mutation, Query};
use std::collections::BTreeMap;
use std::time::Duration;

type Model = BTreeMap<usize, usize>;

fn key(id: usize) -> Key {
    Key::new("s", "c", &format!("{id:05}"))
}
fn text(id: usize, version: usize) -> String {
    format!("ortak belge{id} surum{version} kelime{}", id % 7)
}
fn put(id: usize, version: usize) -> Mutation {
    Mutation::Put {
        document: Document {
            key: key(id),
            title: format!("baslik{id}"),
            text: text(id, version),
            fields: BTreeMap::from([("mtime".into(), serde_json::json!(id as i64))]),
            links: vec![],
        },
        guard: Guard::Any,
    }
}
fn delete(id: usize) -> Mutation {
    Mutation::Delete {
        key: key(id),
        guard: Guard::Any,
    }
}
fn change(db: &mut Database, model: &mut Model, puts: &[(usize, usize)], deletes: &[usize]) {
    let puts = puts.iter().map(|&(id, version)| {
        model.insert(id, version);
        put(id, version)
    });
    let mut all: Vec<_> = puts.collect();
    for id in deletes {
        model.remove(id);
        all.push(delete(*id));
    }
    db.commit(all).unwrap();
    db.flush().unwrap();
}
/// Runs of several sizes with replaced and deleted documents between them.
fn filled(dir: &Path) -> (Database, Model) {
    let _ = std::fs::remove_dir_all(dir);
    let mut db = Database::open(dir).unwrap();
    // Each run stays by itself until the merge under test.
    db.large_merge.keys = 1;
    let mut model = Model::new();
    let first: Vec<_> = (0..300).map(|id| (id, 0)).collect();
    change(&mut db, &mut model, &first, &[]);
    let second: Vec<_> = (250..420).map(|id| (id, 1)).collect();
    change(&mut db, &mut model, &second, &[3, 4, 5]);
    change(&mut db, &mut model, &[(4, 2), (299, 2)], &[260, 400]);
    change(&mut db, &mut model, &[(500, 3)], &[4, 401]);
    db.wait_for_compaction().unwrap();
    assert!(db.runs.len() >= 4, "{} runs", db.runs.len());
    check(&db, &model);
    (db, model)
}
fn check(db: &Database, model: &Model) {
    assert_eq!(db.stats().unwrap().documents, model.len());
    for id in 0..520 {
        let found = db.get(&key(id)).unwrap().map(|s| s.document.text);
        assert_eq!(found, model.get(&id).map(|v| text(id, *v)), "document {id}");
    }
    let mut query = Query::new("s");
    query.count = Count::Exact;
    query.limit = 1;
    for word in ["ortak", "surum0", "surum1", "surum2", "kelime3", "belge4"] {
        query.text = word.into();
        let has = |(id, v): (&usize, &usize)| text(*id, *v).split(' ').any(|w| w.starts_with(word));
        let expected = model.iter().filter(|(id, v)| has((id, v))).count();
        assert_eq!(db.search(&query).unwrap().total.count(), expected, "{word}");
    }
}
fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("fdb-merge-all-{name}-{}", std::process::id()))
}
fn reopened(db: Database, dir: &Path, model: &Model) {
    drop(db);
    let mut db = Database::open(dir).unwrap();
    check(&db, model);
    db.check_integrity().unwrap();
    assert!(db.check_now().unwrap().damaged.is_empty());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_run_without_old_versions_and_deletions() {
    let dir = temp("one");
    let (mut db, mut model) = filled(&dir);
    let snapshot = db.snapshot_reader().unwrap();
    let stats = db.merge_all().unwrap();
    assert_eq!(stats.segments, 1);
    assert_eq!(db.runs[0].index.len(), model.len());
    assert!((0..model.len()).all(|slot| !db.runs[0].index.deleted(slot as u32)));
    check(&db, &model);
    drop(snapshot);
    // A second call has nothing to do and keeps the run.
    let id = db.runs[0].source.id;
    db.merge_all().unwrap();
    assert_eq!(db.runs[0].source.id, id);
    // Later writes and another call.
    change(&mut db, &mut model, &[(7, 9), (510, 9)], &[8]);
    db.merge_all().unwrap();
    assert_eq!(db.runs.len(), 1);
    assert_eq!(db.runs[0].index.len(), model.len());
    check(&db, &model);
    reopened(db, &dir, &model);
}

#[test]
fn everything_deleted_leaves_no_run() {
    let dir = temp("empty");
    let (mut db, mut model) = filled(&dir);
    let all: Vec<_> = model.keys().copied().collect();
    change(&mut db, &mut model, &[], &all);
    assert_eq!(db.merge_all().unwrap().segments, 0);
    check(&db, &model);
    change(&mut db, &mut model, &[(1, 1)], &[]);
    check(&db, &model);
    reopened(db, &dir, &model);
}

/// Groups end at the size limit, which counts live documents only; a
/// deletion stays while an older run may hold its document.
#[test]
fn groups_end_at_the_limit() {
    let dir = temp("groups");
    let (mut db, model) = filled(&dir);
    db.start_merge_all().unwrap();
    db.wait_for_compaction().unwrap();
    assert_eq!(db.runs.len(), 1);
    reopened(db, &dir, &model);

    let (mut db, model) = filled(&dir);
    db.merge_all = Some(Request {
        through: db.sequence,
        done: None,
        // The first run (247 live) alone, the others together.
        size: MergeSize {
            keys: 250,
            bytes: u64::MAX,
        },
    });
    while db.merge_all.is_some() {
        db.advance_merge_all().unwrap();
        db.wait_for_compaction().unwrap();
    }
    assert_eq!(db.runs.len(), 2);
    check(&db, &model);
    let live: usize = db.runs.iter().map(|r| r.index.len()).sum();
    assert!(live >= model.len());
    reopened(db, &dir, &model);
}

/// The host path: polls start, publish and end it, and commits made
/// meanwhile neither wait nor get lost.
#[test]
fn polls_finish_it_beside_commits() {
    let dir = temp("polls");
    let (mut db, mut model) = filled(&dir);
    db.large_merge = LARGE_MERGE;
    let pause = test_jobs::pause(&dir);
    db.start_merge_all().unwrap();
    assert!(db.merge_all_running());
    pause.wait_entered();
    let long = db.job.as_ref().unwrap().output_id;
    for n in 0..60 {
        change(&mut db, &mut model, &[(n, 5), (n + 440, 5)], &[n + 100]);
    }
    assert_eq!(db.job.as_ref().unwrap().output_id, long, "a commit waited");
    assert!(db.runs.len() < 4 + PENDING_RUN_LIMIT + 2);
    check(&db, &model);
    drop(pause);
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    while db.poll_maintenance(Duration::from_millis(5)).unwrap() != crate::MaintenanceStep::Idle {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!db.merge_all_running());
    check(&db, &model);
    reopened(db, &dir, &model);
}

/// Closing gives the step up at once and leaves the files as they were.
#[test]
fn a_close_gives_it_up() {
    let dir = temp("close");
    let (mut db, model) = filled(&dir);
    let names = || -> std::collections::BTreeSet<_> {
        let entries = std::fs::read_dir(&dir).unwrap();
        let names = entries.map(|e| e.unwrap().file_name().into_string().unwrap());
        names
            .filter(|n| n.ends_with(".fdb") && n.starts_with("run-"))
            .collect()
    };
    let before = names();
    let pause = test_jobs::pause(&dir);
    db.start_merge_all().unwrap();
    pause.wait_entered();
    db.job.as_ref().unwrap().stop.as_ref().unwrap().cancel();
    drop(pause);
    assert!(!db.wait_for_compaction().unwrap());
    db.start_merge_all().unwrap();
    drop(db);
    assert_eq!(names(), before);
    let db = Database::open(&dir).unwrap();
    check(&db, &model);
    reopened(db, &dir, &model);
}

/// A damaged run stays as it is, the others are merged around it.
#[test]
fn damaged_runs_are_left_alone() {
    let dir = temp("damage");
    let (mut db, _) = filled(&dir);
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert_eq!(db.runs.len(), 4);
    let source = db.runs[1].source.clone();
    let path = source.path(&dir, "fdb");
    drop(db);
    let mut bytes = std::fs::read(&path).unwrap();
    let at = bytes.len() / 2;
    bytes[at] ^= 1;
    std::fs::write(&path, &bytes).unwrap();
    let mut db = Database::open(&dir).unwrap();
    // Reported as by `maintain_idle`.
    assert!(matches!(db.merge_all(), Err(Error::Corrupt(_))));
    assert!(!db.merge_all_running());
    assert!(db.runs.iter().any(|r| r.source == source));
    // The run before it has no neighbour.
    assert_eq!(db.runs.len(), 3);
    // Deletions of documents in the damaged run and before it still hold.
    assert!(db.get(&key(4)).unwrap().is_none());
    assert!(db.get(&key(400)).unwrap().is_none());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A full disk ends the request with its error; everything stays, and a call
/// with room finishes.
#[test]
fn a_full_disk_leaves_the_runs() {
    use crate::durable::fault::{self, Kind as Fault};
    let dir = temp("full");
    let (mut db, model) = filled(&dir);
    let runs = db.runs.len();
    let resolved = dir.canonicalize().unwrap();
    let pause = test_jobs::pause(&dir);
    db.start_merge_all().unwrap();
    pause.wait_entered();
    fault::set(&resolved, Fault::Full, 0);
    drop(pause);
    let error = db.wait_for_compaction();
    assert!(fault::clear(&resolved).0.is_some());
    assert!(matches!(error, Err(Error::Io(_))), "{error:?}");
    assert!(!db.merge_all_running());
    assert_eq!(db.runs.len(), runs);
    check(&db, &model);
    db.merge_all().unwrap();
    assert_eq!(db.runs.len(), 1);
    reopened(db, &dir, &model);
}

#[test]
fn merge_all_child() {
    let Some(dir) = std::env::var_os("FDB_MERGE_ALL_CHILD") else {
        return;
    };
    let mut db = Database::open(dir).unwrap();
    println!("open");
    db.merge_all().unwrap();
    println!("merged");
}
/// The process ends at any moment of the merge: every document stays, and the
/// next call finishes the work.
#[test]
fn process_kill_at_any_moment() {
    use std::io::BufRead;
    let dir = temp("kill");
    let (db, model) = filled(&dir);
    drop(db);
    let mut finished = 0;
    for round in 0..14 {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "engine::merge_all::tests::merge_all_child",
                "--nocapture",
            ])
            .env("FDB_MERGE_ALL_CHILD", &dir)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        lines
            .find(|l| l.as_ref().unwrap().contains("open"))
            .unwrap()
            .unwrap();
        std::thread::sleep(Duration::from_millis(round * 6));
        let _ = child.kill();
        child.wait().unwrap();
        finished += usize::from(lines.any(|l| l.is_ok_and(|l| l.contains("merged"))));
        let db = Database::open(&dir).unwrap();
        check(&db, &model);
        if db.runs.len() == 1 {
            drop(db);
            filled(&dir);
        }
    }
    println!("{finished} of 14 had finished");
    let mut db = Database::open(&dir).unwrap();
    db.merge_all().unwrap();
    assert_eq!(db.runs.len(), 1);
    reopened(db, &dir, &model);
}
