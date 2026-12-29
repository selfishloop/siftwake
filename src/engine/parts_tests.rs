//! Commits written as several runs: all of the batch or none of it, whatever
//! interrupts it, and the same result as one run.
use super::power_loss_tests::put;
use super::streamed::with_part_rows;
use super::*;
use crate::reclaim::tests::Temp;
use crate::{Mutation, Query};

fn id(n: usize) -> Key {
    super::power_loss_tests::key(n)
}
fn delete(n: usize, guard: Guard) -> Mutation {
    Mutation::Delete { key: id(n), guard }
}
fn found(db: &Database, term: &str) -> Vec<String> {
    let mut q = Query::new("shared");
    q.text = term.into();
    q.matching = crate::Match::Word;
    q.count = crate::Count::Exact;
    q.limit = 1000;
    (db.search(&q).unwrap().hits.into_iter())
        .map(|h| h.key.id)
        .collect()
}
/// Run sources in the folder.
fn sources(dir: &Path) -> Vec<u64> {
    let mut ids: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().into_string().unwrap();
            match crate::reclaim::owned(&name) {
                Some((Kind::Run, id, "swdb")) => Some(id),
                _ => None,
            }
        })
        .collect();
    ids.sort_unstable();
    ids
}
fn published(db: &Database) -> Vec<u64> {
    let mut ids: Vec<_> = db.runs.iter().map(|r| r.source.id).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn a_commit_of_many_parts_is_one_commit() {
    with_part_rows(20, || {
        let temp = Temp::new();
        let mut db = Database::open(&temp.0).unwrap();
        db.commit((0..30).map(|n| put(n, 1, 2))).unwrap();
        // In the WAL or a run of its own: older than every part.
        db.commit([put(999, 1, 2)]).unwrap();
        let reader = db.snapshot_reader().unwrap();
        let before = db.stats().unwrap();
        // Out of key order, with changes and deletions of earlier documents.
        let batch = (0..900usize).map(|n| n * 7 % 900).map(|n| {
            // Nothing of the batch shows while it is written.
            let view = reader.acquire().unwrap();
            assert_eq!(view.document_count(), 31);
            assert_eq!(view.sequence(), before.sequence);
            Ok(match n {
                0..10 => delete(n, Guard::Version { version: 1 }),
                10..30 => put(n, 2, 2),
                _ => put(n, 2, 1 + n % 40),
            })
        });
        db.commit_streamed(batch).unwrap();
        let check = |db: &Database| {
            let stats = db.stats().unwrap();
            assert_eq!(stats.documents, 891);
            assert_eq!(stats.sequence, before.sequence + 1);
            assert_eq!(found(db, "sürüm2").len(), 890);
            assert_eq!(found(db, "sürüm1"), ["999"]);
            for n in [0, 9, 10, 29, 30, 500, 899] {
                let stored = db.get(&id(n)).unwrap();
                assert_eq!(stored.is_some(), n >= 10, "{n}");
                assert_eq!(
                    found(db, &format!("belge{n}")).len(),
                    usize::from(n >= 10),
                    "{n}"
                );
            }
        };
        check(&db);
        assert_eq!(reader.acquire().unwrap().document_count(), 891);
        // 45 parts were merged on the way, and what they were merged from is gone.
        assert!(db.runs.len() < 25, "{} runs", db.runs.len());
        drop(reader);
        db.maintain_idle().unwrap();
        assert_eq!(sources(&temp.0), published(&db));
        check(&db);
        db.check_integrity().unwrap();
        drop(db);
        let db = Database::open(&temp.0).unwrap();
        check(&db);
    });
}

#[test]
fn a_refused_commit_of_many_parts_leaves_nothing() {
    with_part_rows(20, || {
        let temp = Temp::new();
        let mut db = Database::open(&temp.0).unwrap();
        db.commit((0..30).map(|n| put(n, 1, 2))).unwrap();
        let before = (db.stats().unwrap().sequence, sources(&temp.0));
        let refused = |db: &mut Database, last: Vec<Result<Mutation>>, what: &str| {
            let error = db
                .commit_streamed((30..500).map(|n| Ok(put(n, 2, 2))).chain(last))
                .unwrap_err();
            assert!(error.to_string().contains(what), "{what}: {error}");
            let stats = db.stats().unwrap();
            assert_eq!((stats.documents, stats.sequence), (30, before.0));
            assert_eq!(sources(&temp.0), before.1, "{what}");
            assert!(found(db, "sürüm2").is_empty());
        };
        // A key of the first part again: in a merge, or between the last parts.
        refused(&mut db, vec![Ok(put(30, 3, 2))], "duplicate batch key");
        refused(&mut db, vec![Ok(put(495, 3, 2))], "duplicate batch key");
        refused(&mut db, vec![Ok(put(498, 3, 2))], "duplicate batch key");
        // A guard on a document as it was before the commit.
        refused(
            &mut db,
            vec![Ok(delete(700, Guard::Version { version: 1 }))],
            "700",
        );
        refused(
            &mut db,
            vec![Err(Error::Invalid("caller".into()))],
            "caller",
        );
        db.commit((0..500).map(|n| put(n, 2, 2))).unwrap();
        assert_eq!(found(&db, "sürüm2").len(), 500);
        assert!(found(&db, "sürüm1").is_empty());
    });
}

/// Parts a crash left behind: never read, and gone after the next publication.
#[test]
fn parts_of_a_crashed_commit_go_with_the_next_publication() {
    with_part_rows(20, || {
        let temp = Temp::new();
        let mut db = Database::open(&temp.0).unwrap();
        db.commit((0..30).map(|n| put(n, 1, 2))).unwrap();
        db.maintain_idle().unwrap();
        let before = sources(&temp.0);
        // The folder as it is while the commit is being written.
        let crashed = Temp::new();
        std::fs::create_dir_all(&crashed.0).unwrap();
        let batch = (0..500).map(|n| {
            if n == 499 {
                for entry in std::fs::read_dir(&temp.0).unwrap() {
                    let entry = entry.unwrap();
                    // The lock file cannot be read on Windows; the merge
                    // worker may remove what was just listed.
                    let _ = std::fs::copy(entry.path(), crashed.0.join(entry.file_name()));
                }
            }
            Ok(put(n, 2, 2))
        });
        db.commit_streamed(batch).unwrap();
        // How many are left depends on how far merges beside the commit are.
        let left = sources(&crashed.0).len();
        println!("{left} sources, {} before the commit", before.len());
        assert!(left > before.len());
        let mut db = Database::open(&crashed.0).unwrap();
        assert_eq!(db.stats().unwrap().documents, 30);
        assert!(found(&db, "sürüm2").is_empty());
        db.commit([put(40, 3, 2)]).unwrap();
        db.maintain_idle().unwrap();
        db.flush().unwrap();
        db.syncers.closed();
        assert_eq!(sources(&crashed.0), published(&db));
        assert_eq!(db.stats().unwrap().documents, 31);
        db.check_integrity().unwrap();
    });
}
