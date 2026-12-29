//! Commits beside a long merge: a second, small merge keeps the runs few.
use super::*;
use std::sync::mpsc;
use std::time::Duration;

fn put(id: usize, version: usize) -> crate::Mutation {
    crate::Mutation::Put {
        document: crate::Document {
            key: Key::new("shared", "files", &format!("{id:05}")),
            title: String::new(),
            text: format!("ortak belge{id} surum{version}"),
            fields: Default::default(),
            links: vec![],
        },
        guard: crate::Guard::Any,
    }
}
fn check(db: &mut Database, documents: usize, changed: usize) {
    assert_eq!(db.stats().unwrap().documents, documents);
    for id in 0..documents {
        let text = (db
            .get(&Key::new("shared", "files", &format!("{id:05}")))
            .unwrap())
        .unwrap()
        .document
        .text;
        let version = usize::from(id < changed);
        assert_eq!(text, format!("ortak belge{id} surum{version}"));
    }
    let mut query = crate::Query::new("shared");
    query.text = "ortak".into();
    query.count = crate::Count::Exact;
    query.limit = 1;
    assert_eq!(db.search(&query).unwrap().total.count(), documents);
    query.text = "surum1".into();
    assert_eq!(db.search(&query).unwrap().total.count(), changed);
}

#[test]
fn commits_do_not_wait_for_a_long_merge() {
    let _runs = super::streamed::RunCommits::new();
    let dir = std::env::temp_dir().join(format!("fdb-small-merge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut db = Database::open(&dir).unwrap();
    let pause = test_jobs::pause(&dir);
    for start in (0..400).step_by(100) {
        db.commit((start..start + 100).map(|id| put(id, 0)))
            .unwrap();
    }
    pause.wait_entered();
    let long = db.job.as_ref().unwrap().output_id;
    // Rewrites documents of the long merge's inputs, one per commit.
    let (sender, receiver) = mpsc::channel();
    let writer = std::thread::spawn(move || {
        let mut most = 0;
        for id in 0..150 {
            db.commit([put(id, 1)]).unwrap();
            most = most.max(db.runs.len());
            if id % 7 == 0 {
                db.poll_maintenance(Duration::from_millis(1)).unwrap();
            }
        }
        sender.send(()).unwrap();
        (db, most)
    });
    let waited = receiver.recv_timeout(Duration::from_secs(60)).is_err();
    drop(pause); // also lets a waiting commit go on
    let (mut db, most) = writer.join().unwrap();
    assert!(!waited, "a commit waited for the long merge");
    assert!(most <= PENDING_RUN_LIMIT + 1, "{most} runs");
    check(&mut db, 400, 150);
    db.wait_for_compaction().unwrap();
    assert!(db.runs.iter().any(|run| run.source.id == long));
    check(&mut db, 400, 150);
    db.maintain_idle().unwrap();
    db.check_integrity().unwrap();
    check(&mut db, 400, 150);
    drop(db);
    let mut db = Database::open(&dir).unwrap();
    check(&mut db, 400, 150);
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Each run holds half the documents of the one before, so no group is worth
/// a merge by the usual rule. At the run limit the commit merges some of them
/// instead of waiting for the long merge.
#[test]
fn a_commit_at_the_run_limit_merges_small_runs_of_any_sizes() {
    let _runs = super::streamed::RunCommits::new();
    let dir = std::env::temp_dir().join(format!("fdb-steep-runs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut db = Database::open(&dir).unwrap();
    let pause = test_jobs::pause(&dir);
    let mut next = 0;
    let steep = (0..8).rev().map(|n| 1 << n);
    for count in [100; 4].into_iter().chain(steep.clone()).chain(steep) {
        db.commit((next..next + count).map(|id| put(id, 0)))
            .unwrap();
        next += count;
    }
    pause.wait_entered();
    assert_eq!(db.runs.len(), PENDING_RUN_LIMIT);
    assert!(db.small_job.is_none());
    let long = db.job.as_ref().unwrap().output_id;
    let (sender, receiver) = mpsc::channel();
    let writer = std::thread::spawn(move || {
        db.commit([put(next, 0)]).unwrap();
        sender.send(()).unwrap();
        db
    });
    let waited = receiver.recv_timeout(Duration::from_secs(30)).is_err();
    drop(pause);
    let mut db = writer.join().unwrap();
    assert!(!waited, "the commit waited for the long merge");
    assert!(db.runs.len() <= PENDING_RUN_LIMIT);
    check(&mut db, next + 1, 0);
    db.wait_for_compaction().unwrap();
    assert!(db.runs.iter().any(|run| run.source.id == long));
    db.maintain_idle().unwrap();
    db.check_integrity().unwrap();
    drop(db);
    let mut db = Database::open(&dir).unwrap();
    check(&mut db, next + 1, 0);
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A database of many runs too large for another merge: commits wait only for
/// runs that a merge can still take, not because of the full ones.
#[test]
fn full_runs_do_not_make_commits_wait() {
    let _runs = super::streamed::RunCommits::new();
    let dir = std::env::temp_dir().join(format!("fdb-full-runs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // The full runs stay: maintenance does not merge them either.
    let options = crate::Options {
        large_merges: false,
        ..Default::default()
    };
    let mut db = Database::open_with_options(&dir, options).unwrap();
    db.large_merge.keys = 8;
    let full = PENDING_RUN_LIMIT + 4;
    for run in 0..full {
        db.commit((run * 8..run * 8 + 8).map(|id| put(id, 0)))
            .unwrap();
    }
    assert_eq!(db.runs.len(), full);
    let pause = test_jobs::pause(&dir);
    let first = full * 8;
    for id in first..first + 4 {
        db.commit([put(id, 0)]).unwrap();
    }
    pause.wait_entered();
    let (sender, receiver) = mpsc::channel();
    let writer = std::thread::spawn(move || {
        for id in first + 4..first + 14 {
            db.commit([put(id, 0)]).unwrap();
        }
        sender.send(()).unwrap();
        db
    });
    let waited = receiver.recv_timeout(Duration::from_secs(30)).is_err();
    drop(pause);
    let mut db = writer.join().unwrap();
    assert!(!waited, "a commit waited though only full runs are many");
    check(&mut db, first + 14, 0);
    db.maintain_idle().unwrap();
    db.check_integrity().unwrap();
    drop(db);
    let mut db = Database::open(&dir).unwrap();
    check(&mut db, first + 14, 0);
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
}
