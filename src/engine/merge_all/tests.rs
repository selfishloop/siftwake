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
        automatic: false,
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
            .filter(|n| n.ends_with(".swdb") && n.starts_with("run-"))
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
    let path = source.file(&dir);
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
    db.large_merge.keys = FULL;
    println!("open");
    if std::env::var_os("FDB_MERGE_ALL_AUTOMATIC").is_some() {
        db.maintain_idle().unwrap();
    } else {
        db.merge_all().unwrap();
    }
    println!("merged");
}
/// The process ends at any moment of the merge: every document stays, and the
/// next call finishes the work.
#[test]
fn process_kill_at_any_moment() {
    kill_at_any_moment("kill", false, filled);
}
#[test]
fn process_kill_at_any_moment_of_an_automatic_merge() {
    kill_at_any_moment("kill-automatic", true, full_runs);
}
fn kill_at_any_moment(name: &str, automatic: bool, filled: fn(&Path) -> (Database, Model)) {
    use std::io::BufRead;
    let dir = temp(name);
    let (db, model) = filled(&dir);
    drop(db);
    let mut finished = 0;
    for round in 0..14 {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        if automatic {
            child.env("FDB_MERGE_ALL_AUTOMATIC", "1");
        }
        let mut child = child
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

/// `large_merge.keys` of the tests below: runs of more than half are full.
const FULL: usize = 40;

/// The usual merges leave these runs alone, and eight of them are due.
fn full_runs(dir: &Path) -> (Database, Model) {
    full_runs_after(dir, |_| ())
}
/// `prepare` runs before the eighth: its flush may already begin the merge.
fn full_runs_after(dir: &Path, prepare: impl FnOnce(&mut Database)) -> (Database, Model) {
    let (mut db, mut model) = some_full_runs(dir, 7);
    prepare(&mut db);
    change(&mut db, &mut model, &puts(7), &[5, 40]);
    assert_eq!(db.runs.len(), 8);
    check(&db, &model);
    (db, model)
}
/// Thirty documents of its own and two of the run before.
fn puts(run: usize) -> Vec<(usize, usize)> {
    let first = run * 30;
    (first.saturating_sub(2)..first + 30)
        .map(|id| (id, run % 3))
        .collect()
}
fn some_full_runs(dir: &Path, count: usize) -> (Database, Model) {
    let _ = std::fs::remove_dir_all(dir);
    let mut db = Database::open(dir).unwrap();
    db.large_merge.keys = FULL;
    let mut model = Model::new();
    for run in 0..count {
        change(&mut db, &mut model, &puts(run), &[]);
    }
    assert_eq!(db.runs.len(), count);
    (db, model)
}
fn poll_to_idle(db: &mut Database) {
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    while db.poll_maintenance(Duration::from_millis(5)).unwrap() != crate::MaintenanceStep::Idle {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Seven full runs stay, the eighth starts the merge, and the output is not
/// merged again for the next ones.
#[test]
fn eight_full_runs_become_one_by_themselves() {
    let dir = temp("automatic");
    let (mut db, mut model) = some_full_runs(&dir, 7);
    poll_to_idle(&mut db);
    assert_eq!(db.runs.len(), 7);
    let pause = test_jobs::pause(&dir);
    change(&mut db, &mut model, &puts(7), &[5, 40]);
    poll_until_entered(&mut db, &pause);
    assert!(!db.merge_all_running(), "the host asked for nothing");
    // Neither a commit nor a search waits for it.
    change(&mut db, &mut model, &[(9, 2), (500, 2)], &[41]);
    check(&db, &model);
    drop(pause);
    poll_to_idle(&mut db);
    assert_eq!(db.runs.len(), 2);
    assert_eq!(db.runs[0].index.len(), 8 * 30 - 2);
    check(&db, &model);
    let first = db.runs[0].source.id;
    for run in 9..13 {
        change(&mut db, &mut model, &puts(run), &[]);
        poll_to_idle(&mut db);
    }
    assert_eq!(db.runs[0].source.id, first);
    check(&db, &model);
    reopened(db, &dir, &model);
}
fn poll_until_entered(db: &mut Database, pause: &test_jobs::Pause) {
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while db.large_merges.step.is_none() {
        assert!(std::time::Instant::now() < deadline);
        db.poll_maintenance(Duration::from_millis(5)).unwrap();
    }
    pause.wait_entered();
}

#[test]
fn idle_maintenance_merges_full_runs_unless_told_not_to() {
    let dir = temp("idle");
    let (mut db, model) = full_runs(&dir);
    assert_eq!(db.maintain_idle().unwrap().segments, 1);
    check(&db, &model);
    reopened(db, &dir, &model);

    let (db, model) = full_runs(&dir);
    drop(db);
    let options = crate::Options {
        large_merges: false,
        ..Default::default()
    };
    let mut db = Database::open_with_options(&dir, options).unwrap();
    db.large_merge.keys = FULL;
    poll_to_idle(&mut db);
    assert_eq!(db.maintain_idle().unwrap().segments, 8);
    // The host can still ask.
    assert_eq!(db.merge_all().unwrap().segments, 1);
    reopened(db, &dir, &model);
}

/// Commits alone, without a host that polls, begin and publish it too.
#[test]
fn commits_begin_it_without_polls() {
    let dir = temp("commits");
    let (mut db, mut model) = full_runs(&dir);
    for n in 0..200 {
        change(&mut db, &mut model, &[(400 + n % 100, 1)], &[]);
        if db.runs[0].index.len() > FULL * 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(db.runs[0].index.len() > FULL * 2);
    check(&db, &model);
    reopened(db, &dir, &model);
}

/// Without room for a second copy the runs stay, without an error, until
/// there is room.
#[test]
fn a_disk_without_room_keeps_the_runs() {
    let dir = temp("room");
    let (mut db, model) = full_runs_after(&dir, |db| db.large_merges.free = Some(10_000));
    poll_to_idle(&mut db);
    assert_eq!(db.maintain_idle().unwrap().segments, 8);
    poll_to_idle(&mut db);
    assert_eq!(db.runs.len(), 8);
    db.large_merges.free = None;
    assert_eq!(db.maintain_idle().unwrap().segments, 1);
    reopened(db, &dir, &model);
}

/// A step that fails is reported once and not begun again for the same runs.
#[test]
fn a_failed_step_is_not_repeated() {
    use crate::durable::fault::{self, Kind as Fault};
    let dir = temp("failed");
    let mut pause = None;
    let (mut db, mut model) = full_runs_after(&dir, |_| pause = Some(test_jobs::pause(&dir)));
    let pause = pause.unwrap();
    let resolved = dir.canonicalize().unwrap();
    poll_until_entered(&mut db, &pause);
    fault::set(&resolved, Fault::Full, 0);
    drop(pause);
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let error = loop {
        assert!(std::time::Instant::now() < deadline);
        match db.poll_maintenance(Duration::from_millis(5)) {
            Ok(_) => std::thread::sleep(Duration::from_millis(1)),
            Err(error) => break error,
        }
    };
    assert!(fault::clear(&resolved).0.is_some());
    assert!(matches!(error, Error::Io(_)), "{error:?}");
    poll_to_idle(&mut db);
    assert_eq!(db.runs.len(), 8);
    check(&db, &model);
    // With another full run there is something new to try.
    change(&mut db, &mut model, &puts(8), &[]);
    poll_to_idle(&mut db);
    assert_eq!(db.runs.len(), 1);
    check(&db, &model);
    reopened(db, &dir, &model);
}

/// A request of the host during an automatic step still covers every run.
#[test]
fn a_request_during_an_automatic_step() {
    let dir = temp("request");
    let mut pause = None;
    let (mut db, mut model) = full_runs_after(&dir, |_| pause = Some(test_jobs::pause(&dir)));
    let pause = pause.unwrap();
    poll_until_entered(&mut db, &pause);
    change(&mut db, &mut model, &[(3, 7), (400, 7)], &[60]);
    db.start_merge_all().unwrap();
    assert!(db.merge_all_running());
    drop(pause);
    poll_to_idle(&mut db);
    assert!(!db.merge_all_running());
    assert_eq!(db.runs.len(), 1);
    assert_eq!(db.runs[0].index.len(), model.len());
    check(&db, &model);
    reopened(db, &dir, &model);
}

/// The output is too large for the usual cleanup of replaced documents:
/// maintenance rewrites it once a fifth is stale, and then leaves it alone.
#[test]
fn a_large_run_loses_its_stale_documents() {
    let dir = temp("stale");
    let _ = std::fs::remove_dir_all(&dir);
    let mut db = Database::open(&dir).unwrap();
    db.background_revision.records = Some(100);
    let long = |id: usize, version: usize| {
        let Mutation::Put {
            mut document,
            guard,
        } = put(id, version)
        else {
            unreachable!()
        };
        // Incompressible enough for 64 KiB of stale content.
        let mut x = (id * 1000 + version) as u64 + 1;
        for _ in 0..400 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            document.text.push_str(&format!(" {:x}", x >> 20));
        }
        Mutation::Put { document, guard }
    };
    db.commit((0..300).map(|id| long(id, 0)).collect::<Vec<_>>())
        .unwrap();
    db.flush().unwrap();
    poll_to_idle(&mut db);
    let first = db.runs[0].source.clone();
    // The usual merges keep away from it.
    db.large_merge.keys = 100;
    db.commit((0..30).map(|id| long(id, 1)).collect::<Vec<_>>())
        .unwrap();
    db.flush().unwrap();
    poll_to_idle(&mut db);
    assert_eq!(db.runs[0].source, first, "a tenth is not worth it");
    db.commit((30..90).map(|id| long(id, 1)).collect::<Vec<_>>())
        .unwrap();
    db.flush().unwrap();
    poll_to_idle(&mut db);
    assert_eq!(db.runs[0].index.len(), 210);
    let second = db.runs[0].source.clone();
    assert!(second.end * 5 < first.end * 4);
    poll_to_idle(&mut db);
    db.maintain_idle().unwrap();
    assert_eq!(db.runs[0].source, second);
    for id in 0..300 {
        let text = db.get(&key(id)).unwrap().unwrap().document.text;
        assert!(text.contains(if id < 90 { "surum1" } else { "surum0" }));
    }
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn which_full_runs_are_merged() {
    let runs = |sizes: &[usize]| -> Vec<Source> {
        let source = |(id, &keys): (usize, &usize)| Source {
            kind: Kind::Run,
            id: id as u64,
            end: keys as u64 * 100,
            checksum: 0,
            sequence: id as u64,
            keys,
            fdb: false,
        };
        sizes.iter().enumerate().map(source).collect()
    };
    let select = |sizes: &[usize], blocked: &[u64]| {
        let blocked = blocked.iter().copied().collect();
        select_full(&runs(sizes), &blocked, LARGE_MERGE, LARGEST)
    };
    assert_eq!(select(&[], &[]), None);
    assert_eq!(select(&[90_000; 7], &[]), None);
    assert_eq!(select(&[90_000; 8], &[]), Some(0..8));
    // As many as fit in one.
    assert_eq!(select(&[90_000; 13], &[]), Some(0..11));
    // Small ones do not count, but those in between come along.
    let mut mixed = vec![10; 20];
    assert_eq!(select(&mixed, &[]), None);
    mixed.extend([
        90_000, 90_000, 90_000, 5, 90_000, 90_000, 90_000, 90_000, 90_000, 7,
    ]);
    assert_eq!(select(&mixed, &[]), Some(20..29));
    // The output of one merge is not taken again for eight more.
    let mut after = vec![720_000];
    after.extend([90_000; 7]);
    assert_eq!(select(&after, &[]), None);
    after.push(90_000);
    assert_eq!(select(&after, &[]), Some(1..9));
    assert_eq!(select(&[90_000; 9], &[4]), None);
}

/// Merges of new commits do not follow one another for ever while the step
/// waits for its turn.
#[test]
fn steady_commits_do_not_keep_it_from_beginning() {
    let dir = temp("steady");
    let (mut db, mut model) = filled(&dir);
    db.large_merge = LARGE_MERGE;
    let pause = test_jobs::pause(&dir);
    assert!(db.start_compaction_mode(false).unwrap());
    pause.wait_entered();
    let usual = db.job.as_ref().unwrap().output_id;
    db.start_merge_all().unwrap();
    // Without the wait these start a merge of small runs beside that one.
    for n in 0..10 {
        change(&mut db, &mut model, &[(n, 5), (n + 440, 5)], &[n + 100]);
        db.poll_maintenance(Duration::ZERO).unwrap();
        assert!(db.small_job.is_none(), "a merge went before it");
    }
    assert_eq!(db.job.as_ref().unwrap().output_id, usual);
    // At the limit commits go before it again.
    for n in 10..40 {
        change(&mut db, &mut model, &[(n, 5), (n + 440, 5)], &[n + 100]);
    }
    assert!(db.runs.len() <= PENDING_RUN_LIMIT + 2, "{}", db.runs.len());
    drop(pause);
    let began = |db: &Database| db.job.as_ref().is_some_and(|job| job.stop.is_some());
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let mut n = 0;
    while !began(&db) && db.merge_all_running() {
        assert!(std::time::Instant::now() < deadline, "it never began");
        change(&mut db, &mut model, &[(n % 500, 6)], &[]);
        n += 1;
        db.poll_maintenance(Duration::ZERO).unwrap();
    }
    db.maintain_idle().unwrap();
    check(&db, &model);
    reopened(db, &dir, &model);
}
