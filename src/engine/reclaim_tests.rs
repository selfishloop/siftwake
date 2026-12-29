use super::*;
use crate::reclaim::tests::{Temp, doc, put};
use std::sync::mpsc;
use std::time::Duration;

fn seed(t: &Temp) -> Database {
    let mut db = Database::open(&t.0).unwrap();
    for id in ["a", "b"] {
        db.commit(vec![put(id)]).unwrap();
        db.flush().unwrap();
    }
    db
}

#[test]
fn pinned_retired_reader_survives_merge_then_releases_all_owned_files() {
    let t = Temp::new();
    let mut db = seed(&t);
    let reader = db.runs[0].clone();
    let source = reader.source.file(&t.0);
    assert!(db.start_compaction().unwrap());
    db.wait_for_compaction().unwrap();
    assert!(source.exists());
    assert_eq!(
        reader.index.get(&doc("a").key).unwrap().unwrap().document,
        doc("a")
    );
    assert_eq!(db.reclaim_obsolete().unwrap().removed_files, 0);
    drop(reader);
    assert!(db.reclaim_obsolete().unwrap().removed_files >= 2);
    assert!(!source.exists());
    assert!(!source.with_extension("idx").exists());
    db.check_integrity().unwrap();
}

/// A merge whose inputs were still open when it was installed leaves their
/// files to the next poll. Without one the close removes them.
#[test]
fn inputs_open_at_the_install_are_gone_once_the_database_is_closed() {
    let t = Temp::new();
    let mut db = seed(&t);
    let reader = db.runs[0].clone();
    let source = reader.source.file(&t.0);
    assert!(db.start_compaction().unwrap());
    db.wait_for_compaction().unwrap();
    db.syncers.closed();
    assert!(source.exists());
    drop(reader);
    drop(db);
    assert!(!source.exists());
    let db = Database::open(&t.0).unwrap();
    db.check_integrity().unwrap();
    assert!(db.get(&doc("a").key).unwrap().is_some());
}

/// The removal a commit leaves to its kept thread: it is done by the time the
/// database is closed, and one beside it does not fail.
#[test]
fn files_a_commit_left_are_gone_once_the_database_is_closed() {
    let _runs = super::streamed::RunCommits::new();
    let t = Temp::new();
    let mut db = seed(&t);
    // The ID of a log, so of no run.
    let obsolete = t.0.join(format!("run-{:016x}.vfy", db.active.id));
    for n in 0..20u8 {
        fs::write(&obsolete, b"old").unwrap();
        let removal = db.removal().unwrap().unwrap();
        db.commit(vec![put(&format!("k{n}"))]).unwrap();
        removal.run().unwrap();
    }
    fs::write(&obsolete, b"old").unwrap();
    db.commit(vec![put("last")]).unwrap();
    drop(db);
    assert!(!obsolete.exists());
    let db = Database::open(&t.0).unwrap();
    db.check_integrity().unwrap();
    assert!(db.get(&doc("last").key).unwrap().is_some());
}

#[test]
fn unpublished_worker_output_below_a_newer_root_is_pinned_until_install() {
    let t = Temp::new();
    let mut db = seed(&t);
    let id = db.allocate().unwrap();
    let sequence = db.sequence;
    let changes = vec![
        Change::Put {
            stored: db.get(&doc("a").key).unwrap().unwrap(),
        },
        Change::Put {
            stored: db.get(&doc("b").key).unwrap().unwrap(),
        },
    ];
    let (ready_tx, ready_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let root = t.0.clone();
    let handle = std::thread::spawn(move || {
        let run = write_run_prepared(&root, id, sequence, changes.into_iter().map(Ok), |_| Ok(()))?;
        ready_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        Ok(JobOutput::Replace(run, None))
    });
    db.job = Some(Job {
        inputs: db.descriptors(),
        output_id: id,
        handle,
        cancel: None,
        revision: false,
        stop: None,
    });
    ready_rx.recv_timeout(Duration::from_secs(20)).unwrap();
    db.commit(vec![put("c")]).unwrap();
    db.flush().unwrap();
    assert!(db.generation > id);
    let output = t.0.join(format!("run-{id:016x}.swdb"));
    let before = fs::read(&output).unwrap();
    db.reclaim_obsolete().unwrap();
    assert_eq!(fs::read(&output).unwrap(), before);
    assert!(output.with_extension("idx").exists());
    release_tx.send(()).unwrap();
    db.wait_for_compaction().unwrap();
    assert_eq!(db.stats().unwrap().documents, 3);
    db.check_integrity().unwrap();
    drop(db);
    let db = Database::open(&t.0).unwrap();
    for id in ["a", "b", "c"] {
        assert_eq!(db.get(&doc(id).key).unwrap().unwrap().document, doc(id));
    }
}

#[test]
fn drop_keeps_database_lock_until_worker_has_stopped() {
    let t = Temp::new();
    let mut db = seed(&t);
    let (release_tx, release_rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        release_rx.recv().unwrap();
        Err(Error::Invalid("test worker stopped".into()))
    });
    let id = db.allocate().unwrap();
    db.job = Some(Job {
        inputs: db.descriptors(),
        output_id: id,
        handle,
        cancel: None,
        revision: false,
        stop: None,
    });
    let (start_tx, start_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let closing = std::thread::spawn(move || {
        start_tx.send(()).unwrap();
        drop(db);
        done_tx.send(()).unwrap();
    });
    start_rx.recv().unwrap();
    assert!(done_rx.recv_timeout(Duration::from_millis(50)).is_err());
    assert!(matches!(Database::open(&t.0), Err(Error::Locked)));
    release_tx.send(()).unwrap();
    closing.join().unwrap();
    done_rx.recv().unwrap();
    Database::open(&t.0).unwrap().check_integrity().unwrap();
}

#[test]
fn future_orphan_id_is_not_reused_and_is_collected_after_next_publication() {
    let t = Temp::new();
    let db = seed(&t);
    let generation = db.generation;
    drop(db);
    let orphan = t.0.join(format!("run-{:016x}.swdb", generation + 4));
    fs::write(&orphan, b"unpublished").unwrap();
    let mut db = Database::open(&t.0).unwrap();
    assert!(orphan.exists());
    assert!(db.next_id > generation + 4);
    db.commit(vec![put("c")]).unwrap();
    db.flush().unwrap();
    db.syncers.closed();
    assert!(!orphan.exists());
    assert!(db.generation > generation + 4);
    db.check_integrity().unwrap();
}

#[test]
fn active_wal_tail_updates_and_deletes_survive_reclamation() {
    let t = Temp::new();
    let mut db = seed(&t);
    db.commit(vec![
        put("c"),
        Mutation::Delete {
            key: doc("b").key,
            guard: Guard::Any,
        },
    ])
    .unwrap();
    let wal = db.active.id;
    let bytes = fs::read(manifest::path(&t.0, wal, "swdb")).unwrap();
    db.reclaim_obsolete().unwrap();
    assert_eq!(fs::read(manifest::path(&t.0, wal, "swdb")).unwrap(), bytes);
    drop(db);
    let db = Database::open(&t.0).unwrap();
    assert!(db.get(&doc("b").key).unwrap().is_none());
    assert_eq!(db.get(&doc("c").key).unwrap().unwrap().version, 3);
    assert_eq!(db.stats().unwrap().documents, 2);
}

#[cfg(windows)]
#[test]
fn locked_obsolete_file_can_be_retried_without_poisoning_writes() {
    let t = Temp::new();
    let mut db = seed(&t);
    db.syncers.closed();
    let old = t.0.join("generation-0000000000000001.swdb");
    fs::write(&old, b"old").unwrap();
    let locked = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&old)
        .unwrap();
    assert!(matches!(db.reclaim_obsolete(), Err(Error::Io(_))));
    db.commit(vec![put("c")]).unwrap();
    assert!(db.get(&doc("c").key).unwrap().is_some());
    db.syncers.closed();
    drop(locked);
    assert!(db.reclaim_obsolete().unwrap().removed_files >= 1);
    assert!(!old.exists());
}

/// A reader that drops the last snapshot of a merged run closes its files a
/// moment after the run counts as unused, and Windows refuses to remove them.
#[cfg(windows)]
#[test]
fn maintenance_goes_on_past_a_file_still_being_closed() {
    let t = Temp::new();
    let mut db = seed(&t);
    db.syncers.closed();
    let busy = t.0.join("generation-0000000000000001.swdb");
    let other = t.0.join("generation-0000000000000001.idx");
    let hold = || {
        fs::write(&busy, b"old").unwrap();
        fs::write(&other, b"old").unwrap();
        (OpenOptions::new().read(true).share_mode(1))
            .open(&busy)
            .unwrap()
    };
    let until_gone = |db: &mut Database| {
        let start = std::time::Instant::now();
        while busy.exists() {
            db.poll_maintenance(std::time::Duration::from_millis(5))
                .unwrap();
            assert!(start.elapsed().as_secs() < 20);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };

    let held = hold();
    db.background_revision.collect = true;
    db.poll_maintenance(std::time::Duration::from_millis(5))
        .unwrap();
    assert!(busy.exists() && !other.exists());
    assert!(db.background_revision.cleanup_pending());
    drop(held);
    until_gone(&mut db);

    let held = hold();
    db.maintain_idle().unwrap();
    assert!(busy.exists() && !other.exists());
    drop(held);
    until_gone(&mut db);

    // Another program that keeps it open does not keep the host busy.
    let held = hold();
    db.background_revision.collect = true;
    let start = std::time::Instant::now();
    while db.background_revision.cleanup_pending() {
        db.poll_maintenance(std::time::Duration::from_millis(5))
            .unwrap();
        assert!(start.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    drop(held);
    // The next publication takes it.
    db.commit(vec![put("c")]).unwrap();
    db.flush().unwrap();
    db.syncers.closed();
    assert!(!busy.exists());
    db.check_integrity().unwrap();
}

fn wal_files(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("generation-") && n.ends_with(".swdb"))
        .count()
}

/// A streamed commit skips the cleanup passes of the flushes inside it and
/// runs one after its own publication, which takes its previous WAL.
#[test]
fn streamed_commit_reclaims_its_previous_wal_once_published() {
    let _runs = super::streamed::RunCommits::new();
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    db.flush().unwrap();
    for id in ["a", "b", "c"] {
        db.commit(vec![put(id)]).unwrap();
        db.syncers.closed();
        assert_eq!(wal_files(&t.0), 1);
    }
    drop(db);
    let db = Database::open(&t.0).unwrap();
    for id in ["a", "b", "c"] {
        assert_eq!(db.get(&doc(id).key).unwrap().unwrap().document, doc(id));
    }
    db.check_integrity().unwrap();
}
