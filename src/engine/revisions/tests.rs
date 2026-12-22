use super::*;
use crate::reclaim::tests::{Temp, doc};

fn put(id: usize, revision: &str) -> Mutation {
    let mut document = doc(&format!("{id:04}"));
    document.text = format!("{revision} payload {}", crate::reclaim::tests::filler(256));
    Mutation::Put {
        document,
        guard: Guard::Any,
    }
}

fn seed(t: &Temp) -> Database {
    let mut db = Database::open(&t.0).unwrap();
    db.commit((0..80).map(|id| put(id, "oldrevision")).collect::<Vec<_>>())
        .unwrap();
    db.flush().unwrap();
    db.commit(
        (0..40)
            .map(|id| {
                if id < 20 {
                    put(id, "newrevision")
                } else {
                    Mutation::Delete {
                        key: doc(&format!("{id:04}")).key,
                        guard: Guard::Any,
                    }
                }
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    db.flush().unwrap();
    db
}

#[test]
fn idle_notification_reclaims_thirty_rounds_of_obsolete_barriers_without_resurrection() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    db.set_revision_reclamation(true);
    let reader = db.snapshot_reader().unwrap();
    let mut pin = None;
    for round in 0..30 {
        db.commit(
            (0..160)
                .map(|n| put(round * 160 + n, "alive"))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        db.flush().unwrap();
        if round == 0 {
            pin = Some(reader.acquire().unwrap());
        }
        db.commit(
            (0..160)
                .map(|n| Mutation::Delete {
                    key: doc(&format!("{:04}", round * 160 + n)).key,
                    guard: Guard::Any,
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
        db.maintain_idle().unwrap();
        assert_eq!(db.stats().unwrap().documents, 0);
        assert_eq!(
            db.segment_liveness()
                .unwrap()
                .iter()
                .map(|s| s.tombstones)
                .sum::<usize>(),
            0
        );
        let mut q = Query::new("shared");
        q.text = "alive".into();
        assert_eq!(
            db.search(&crate::model::exact_count(&q))
                .unwrap()
                .total
                .count(),
            0
        );
        assert_eq!(
            pin.as_ref()
                .unwrap()
                .search(&crate::model::exact_count(&q))
                .unwrap()
                .total
                .count(),
            160
        );
    }
    drop(pin);
    drop(reader);
    drop(db);
    let db = Database::open(&t.0).unwrap();
    assert_eq!(db.stats().unwrap().documents, 0);
    db.check_integrity().unwrap();
}

#[test]
fn rewrite_preserves_barriers_pins_pending_delta_and_reused_postings() {
    let t = Temp::new();
    let mut db = seed(&t);
    let old = db.runs[0].clone();
    let path = old.source.path(&t.0, "fdb");
    let before = db.segment_liveness().unwrap();
    assert_eq!(before[0].dead_records, 40);
    assert!(before[0].dead_payload_bytes >= 64 * 1024);
    assert!(db.start_revision_reclamation().unwrap());
    // Query the published view while its replacement is being constructed.
    let mut query = Query::new("shared");
    query.text = "newrevision".into();
    assert_eq!(
        db.search(&crate::model::exact_count(&query))
            .unwrap()
            .total
            .count(),
        20
    );
    query.text = "oldrevision".into();
    assert_eq!(
        db.search(&crate::model::exact_count(&query))
            .unwrap()
            .total
            .count(),
        40
    );
    // A later unflushed update must win even if worker completion races it.
    db.commit(vec![put(79, "latestrevision")]).unwrap();
    let sequence = db.sequence;
    db.wait_for_compaction().unwrap();
    // Responsive work may have been cancelled by that writer. Complete its
    // retry while the new delta is still resident, then test pin retirement.
    if db.runs.iter().any(|r| r.source.path(&t.0, "fdb") == path) {
        assert!(db.start_revision_reclamation().unwrap());
        db.wait_for_compaction().unwrap();
    }
    assert_eq!(db.sequence, sequence);
    #[cfg(windows)]
    {
        let rewritten = db
            .runs
            .iter()
            .find(|r| r.source.id != old.source.id && r.source.sequence == old.source.sequence)
            .unwrap();
        assert!(
            OpenOptions::new()
                .write(true)
                .open(rewritten.source.path(&t.0, "fdb"))
                .is_err(),
            "validated output must retain an immutable source lease"
        );
    }
    assert_eq!(db.count, 60);
    assert!(path.exists());
    assert!(
        old.index
            .get(&doc("0000").key)
            .unwrap()
            .unwrap()
            .document
            .text
            .starts_with("oldrevision")
    );
    for id in 20..40 {
        assert!(db.get(&doc(&format!("{id:04}")).key).unwrap().is_none());
    }
    assert!(
        db.get(&doc("0079").key)
            .unwrap()
            .unwrap()
            .document
            .text
            .starts_with("latestrevision")
    );
    db.check_integrity().unwrap();
    drop(old);
    db.reclaim_obsolete().unwrap();
    assert!(!path.exists());
    drop(db);
    let db = Database::open(&t.0).unwrap();
    assert_eq!(
        db.search(&crate::model::exact_count(&query))
            .unwrap()
            .total
            .count(),
        39
    );
    db.check_integrity().unwrap();
}

#[test]
fn fully_dead_sources_retire_without_an_output_and_respect_reader_pin() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    db.commit((0..80).map(|id| put(id, "original")).collect::<Vec<_>>())
        .unwrap();
    db.flush().unwrap();
    let pinned = db.runs[0].clone();
    let old = pinned.source.path(&t.0, "fdb");
    db.commit((0..80).map(|id| put(id, "replacement")).collect::<Vec<_>>())
        .unwrap();
    db.flush().unwrap();
    let sequence = db.sequence;
    assert_eq!(db.segment_liveness().unwrap()[0].live_records, 0);
    assert!(db.start_revision_reclamation().unwrap());
    let output = db.job.as_ref().unwrap().output_id;
    assert!(db.wait_for_compaction().unwrap());
    assert!(!t.0.join(format!("run-{output:016x}.fdb")).exists());
    assert_eq!(db.runs.len(), 1);
    assert_eq!(db.sequence, sequence);
    assert!(old.exists());
    assert!(
        pinned
            .index
            .get(&doc("0000").key)
            .unwrap()
            .unwrap()
            .document
            .text
            .starts_with("original")
    );
    drop(pinned);
    db.reclaim_obsolete().unwrap();
    assert!(!old.exists());
    db.check_integrity().unwrap();
    drop(db);
    assert!(
        Database::open(&t.0)
            .unwrap()
            .get(&doc("0000").key)
            .unwrap()
            .unwrap()
            .document
            .text
            .starts_with("replacement")
    );
}

#[test]
fn cancellation_never_publishes_or_discards_acknowledged_revisions() {
    let t = Temp::new();
    let mut db = seed(&t);
    let generation = db.generation;
    let block = test_jobs::pause(&t.0);
    assert!(db.start_revision_reclamation().unwrap());
    block.wait_entered();
    db.job.as_ref().unwrap().cancel.as_ref().unwrap().cancel();
    drop(block);
    let installed = db.wait_for_compaction().unwrap();
    assert!(!installed);
    if !installed {
        assert_eq!(db.generation, generation);
    }
    assert!(
        db.get(&doc("0000").key)
            .unwrap()
            .unwrap()
            .document
            .text
            .starts_with("newrevision")
    );
    assert!(db.get(&doc("0020").key).unwrap().is_none());
    db.commit([Ok(put(79, "aftercancel"))]).unwrap();
    db.check_integrity().unwrap();
    drop(db);
    assert!(
        Database::open(&t.0)
            .unwrap()
            .get(&doc("0079").key)
            .unwrap()
            .unwrap()
            .document
            .text
            .starts_with("aftercancel")
    );
}

#[test]
fn search_keeps_updates_deletes_and_empty_segment_totals() {
    let t = Temp::new();
    let mut db = seed(&t);
    for (text, total) in [
        ("oldrevision", 40),
        ("newrevision", 20),
        ("oldrevision payload", 40),
        ("newrevision payload", 20),
        ("oldrevision newrevision", 0),
        ("payload", 60),
    ] {
        let mut query = Query::new("shared");
        query.text = text.into();
        let page = db.search(&crate::model::exact_count(&query)).unwrap();
        assert_eq!(page.total.count(), total, "{text}");
        assert!(
            page.hits
                .iter()
                .all(|d| !(20..40).contains(&d.key.id.parse::<usize>().unwrap()))
        );
    }
    // Every prior segment is now masked, including its tombstones. The new
    // complete revision must be the sole visible result set, before and after
    // flush. This exercises the empty-run shortcut as well as cached AND lists.
    db.commit(
        (0..80)
            .map(|id| put(id, "finalrevision"))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    for flush in [false, true] {
        if flush {
            db.flush().unwrap();
        }
        for (text, total) in [
            ("oldrevision", 0),
            ("newrevision", 0),
            ("finalrevision payload", 80),
        ] {
            let mut q = Query::new("shared");
            q.text = text.into();
            assert_eq!(
                db.search(&crate::model::exact_count(&q))
                    .unwrap()
                    .total
                    .count(),
                total
            );
        }
    }
    db.check_integrity().unwrap();
}

#[test]
fn reopen_rejects_truncated_and_single_byte_corrupt_source_with_good_cache() {
    use std::io::{Read, Seek, SeekFrom, Write};
    for truncate in [false, true] {
        let t = Temp::new();
        let db = seed(&t);
        let path = db.runs[0].source.path(&t.0, "fdb");
        drop(db); // immutable Windows source leases deny concurrent mutation
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        if truncate {
            file.set_len(40).unwrap();
        } else {
            file.seek(SeekFrom::Start(60)).unwrap();
            let mut b = [0];
            file.read_exact(&mut b).unwrap();
            b[0] ^= 1;
            file.seek(SeekFrom::Start(60)).unwrap();
            file.write_all(&b).unwrap();
        }
        file.sync_all().unwrap();
        drop(file);
        assert!(Database::open(&t.0).is_err());
    }
}

#[test]
fn worker_rechecks_source_binding_before_publishing_replacement() {
    let t = Temp::new();
    let mut db = seed(&t);
    let generation = db.generation;
    // No live source can be mutated through its Windows immutable lease. An
    // incorrect worker binding must not be published.
    db.runs[0].source.checksum ^= 1;
    assert!(db.start_revision_reclamation().unwrap());
    // Nothing is published, and maintenance leaves the run alone.
    assert!(!db.wait_for_compaction().unwrap());
    assert_eq!(db.damaged_runs(), 1);
    assert_eq!(db.generation, generation);
    drop(db);
    Database::open(&t.0).unwrap().check_integrity().unwrap();
}

/// A revision output carries a word dictionary mapped from its input's, so
/// word queries never fall back to verifying every trigram candidate while
/// no maintenance runs; the dictionary stays bound after a reopen. Covers
/// the paced and unpaced job and the background revision that `poll_maintenance`
/// (the C ABI tick) schedules.
#[test]
fn rewrite_output_keeps_a_word_dictionary() {
    for (responsive, background) in [(true, false), (false, false), (true, true)] {
        let t = Temp::new();
        let mut db = seed(&t);
        db.set_revision_maintenance_responsive(responsive);
        let old = db.runs[0].clone();
        assert!(old.index.word_index().is_some());
        if background {
            assert!(db.schedule_background_revision().unwrap());
            assert!(db.finish_background_revision(true).unwrap());
        } else {
            assert!(db.start_revision_reclamation().unwrap());
            db.wait_for_compaction().unwrap();
        }
        let rewritten = db
            .runs
            .iter()
            .find(|r| r.source.id != old.source.id && r.source.sequence == old.source.sequence)
            .unwrap();
        let words = rewritten
            .index
            .word_index()
            .expect("revision output dictionary");
        assert_eq!(words.slots(), rewritten.index.len() as u64);
        assert!(words.has_grams(), "revision output gram lists");
        let mut query = Query::new("shared");
        query.matching = crate::Match::Word;
        for (text, count) in [("oldrevision", 40), ("newrevision", 20), ("payload", 60)] {
            query.text = text.into();
            let exact = crate::model::exact_count(&query);
            assert_eq!(db.search(&exact).unwrap().total.count(), count, "{text}");
        }
        drop(db);
        let db = Database::open(&t.0).unwrap();
        assert!(db.runs.iter().all(|r| r.index.word_index().is_some()));
        query.text = "oldrevision".into();
        let exact = crate::model::exact_count(&query);
        assert_eq!(db.search(&exact).unwrap().total.count(), 40);
        db.check_integrity().unwrap();
    }
}

/// A revision output also carries the mtime order of its input: an
/// mtime-ranked query does not open every match until maintenance has built
/// one. Publishing it reads no key of the runs that did not change.
#[test]
fn rewrite_output_keeps_the_mtime_order_and_visibility() {
    let mtime = |id: usize| ((id * 37) % 80) as i64;
    for (responsive, background) in [(true, false), (false, false), (true, true)] {
        let t = Temp::new();
        let mut db = Database::open(&t.0).unwrap();
        let dated = |id: usize, text: &str| {
            let Mutation::Put {
                mut document,
                guard,
            } = put(id, text)
            else {
                unreachable!()
            };
            (document.fields).insert("mtime".into(), mtime(id).into());
            Mutation::Put { document, guard }
        };
        db.commit(
            (0..80)
                .map(|id| dated(id, "oldrevision"))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        db.flush().unwrap();
        db.commit(
            (0..40)
                .map(|id| {
                    if id < 20 {
                        dated(id, "newrevision")
                    } else {
                        Mutation::Delete {
                            key: doc(&format!("{id:04}")).key,
                            guard: Guard::Any,
                        }
                    }
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
        db.flush().unwrap();
        db.set_revision_maintenance_responsive(responsive);
        let reader = db.snapshot_reader().unwrap();
        let before = reader.publication_stats();
        let old = db.runs[0].source.clone();
        if background {
            assert!(db.schedule_background_revision().unwrap());
            assert!(db.finish_background_revision(true).unwrap());
        } else {
            assert!(db.start_revision_reclamation().unwrap());
            db.wait_for_compaction().unwrap();
        }
        let rewritten = (db.runs.iter())
            .find(|r| r.source.id != old.id && r.source.sequence == old.sequence)
            .unwrap();
        assert!(rewritten.index.len() < 80);
        assert!(rewritten.index.order_bytes().is_some_and(|b| b > 0));
        // Test builds compare the reused masks with the full ones.
        let after = reader.publication_stats();
        assert_eq!(after.mask_full_rebuilds, before.mask_full_rebuilds);
        let mut query = Query::new("shared");
        query.text = "payload".into();
        query.limit = 100;
        let query = crate::model::sorted_by(&query, "mtime", crate::SortOrder::Desc);
        let mut wanted: Vec<usize> = (0..20).chain(40..80).collect();
        wanted.sort_by_key(|&id| std::cmp::Reverse(mtime(id)));
        let wanted: Vec<_> = (wanted.iter())
            .map(|id| doc(&format!("{id:04}")).key)
            .collect();
        let keys = |page: crate::Page| page.hits.into_iter().map(|h| h.key).collect::<Vec<_>>();
        assert_eq!(keys(db.search(&query).unwrap()), wanted);
        let view = reader.acquire().unwrap();
        assert_eq!(keys(view.search(&query).unwrap()), wanted);
        drop((view, reader, db));
        let db = Database::open(&t.0).unwrap();
        assert!(db.runs.iter().any(|r| r.index.order_bytes().is_some()));
        assert_eq!(keys(db.search(&query).unwrap()), wanted);
        db.check_integrity().unwrap();
    }
}
