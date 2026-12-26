use super::*;
use crate::reclaim::tests::{Temp, doc};

fn change(id: usize, version: u64, deleted: bool) -> Change {
    let key = doc(&format!("{id:04}")).key;
    if deleted {
        Change::Delete { key }
    } else {
        let mut document = doc(&format!("{id:04}"));
        document.text = format!("version{version} id{id}");
        Change::Put {
            stored: StoredDocument { document, version },
        }
    }
}
fn layout(t: &Temp, base: usize) -> Database {
    let mut db = Database::open(&t.0).unwrap();
    let groups = vec![
        (0..base).map(|n| change(n, 1, false)).collect::<Vec<_>>(),
        vec![
            change(0, 2, false),
            change(1, 2, false),
            change(2, 2, true),
            change(70, 2, false),
        ],
        vec![
            change(0, 3, false),
            change(1, 3, true),
            change(71, 3, false),
        ],
        vec![
            change(0, 4, false),
            change(5, 4, false),
            change(71, 4, true),
            change(72, 4, false),
        ],
    ];
    let mut latest = BTreeMap::new();
    for (n, group) in groups.into_iter().enumerate() {
        for c in &group {
            match c {
                Change::Put { stored } => {
                    latest.insert(stored.document.key.clone(), true);
                }
                Change::Delete { key } => {
                    latest.insert(key.clone(), false);
                }
            }
        }
        let id = db.allocate().unwrap();
        let run = write_run_prepared(
            &t.0,
            id,
            n as u64 + 1,
            group.into_iter().map(Ok),
            |_| Ok(()),
        )
        .unwrap();
        db.runs.push(run);
    }
    db.sequence = 4;
    db.count = latest.values().filter(|&&v| v).count();
    publish(t, &mut db);
    db
}
/// Publishes runs added by hand.
fn publish(t: &Temp, db: &mut Database) {
    let id = db.allocate().unwrap();
    let (log, active) = manifest::new_active(&t.0, id, db.sequence).unwrap();
    db.log = log;
    db.active = active;
    let id = db.allocate().unwrap();
    db.publish(
        id,
        &Manifest {
            version: 3,
            runs: db.descriptors(),
            active: db.active.clone(),
        },
    )
    .unwrap();
}
fn install_window(db: &mut Database, start: usize, end: usize) {
    let inputs = db.runs[start..end].to_vec();
    let sources = inputs.iter().map(|r| r.source.clone()).collect();
    let id = db.allocate().unwrap();
    let seq = inputs.last().unwrap().source.sequence;
    let dir = db.dir.clone();
    let handle = std::thread::spawn(move || {
        let changes = MergeKeys::new(&inputs)?.map(|item| {
            let (n, slot) = item?;
            let index = &inputs[n].index;
            Ok(if index.deleted(slot) {
                Change::Delete {
                    key: index.key(slot)?,
                }
            } else {
                Change::Put {
                    stored: index.get(&index.key(slot)?)?.unwrap(),
                }
            })
        });
        write_run_prepared(&dir, id, seq, changes, |_| Ok(()))
            .map(|run| JobOutput::Replace(run, None))
    });
    assert!(
        db.install(Job {
            inputs: sources,
            output_id: id,
            handle,
            cancel: None,
            revision: false,
            stop: None,
        })
        .unwrap()
    );
}
fn verify_window(start: usize, end: usize, base: usize, shadow: bool) {
    let t = Temp::new();
    let mut db = layout(&t, base);
    db.set_revision_reclamation(false); // Isolate the controlled merge window.
    let reader = db.snapshot_reader().unwrap();
    if shadow {
        // Active-layer rows over the runs: the WAL layer keeps them unflushed.
        db.set_streamed_wal_layer(true).unwrap();
        let mut document = doc("0001");
        document.text = "active latest".into();
        db.commit(vec![
            Mutation::Put {
                document,
                guard: Guard::Any,
            },
            Mutation::Delete {
                key: doc("0070").key,
                guard: Guard::Any,
            },
        ])
        .unwrap();
    }
    let old = reader.acquire().unwrap();
    let seq = old.sequence();
    let queries = ["", "version", "active", "id0", "id1"].map(|text| {
        let mut q = Query::new("shared");
        q.text = text.into();
        q
    });
    let pages = queries
        .iter()
        .map(|q| old.search(&crate::model::exact_count(q)).unwrap())
        .collect::<Vec<_>>();
    let before = (0..80)
        .map(|n| old.get(&doc(&format!("{n:04}")).key).unwrap())
        .collect::<Vec<_>>();
    let retired = db.runs[start..end]
        .iter()
        .map(|r| r.source.path(&t.0, "fdb"))
        .collect::<Vec<_>>();
    let counters = reader.publication_stats();
    install_window(&mut db, start, end);
    let after = reader.publication_stats();
    assert_eq!(after.mask_full_rebuilds, counters.mask_full_rebuilds);
    assert_eq!(
        after.mask_incremental_publications,
        counters.mask_incremental_publications + 1
    );
    let current = reader.acquire().unwrap();
    assert_eq!(current.sequence(), seq);
    for (q, wanted) in queries.iter().zip(pages) {
        for got in [
            current.search(&crate::model::exact_count(q)).unwrap(),
            old.search(&crate::model::exact_count(q)).unwrap(),
        ] {
            assert_eq!(
                (got.total.count(), got.sequence, &got.hits),
                (wanted.total.count(), wanted.sequence, &wanted.hits)
            );
        }
    }
    assert_eq!(
        current.view().full_snapshot_masks().unwrap(),
        db.full_snapshot_masks().unwrap()
    );
    for (n, wanted) in before.iter().enumerate() {
        let key = doc(&format!("{n:04}")).key;
        assert_eq!(&current.get(&key).unwrap(), wanted);
        assert_eq!(&old.get(&key).unwrap(), wanted);
    }
    assert!(retired.iter().all(|p| p.exists()));
    // On Windows a kept thread still closes the files of the merged runs.
    db.syncers.closed();
    old.release();
    assert!(retired.iter().all(|p| !p.exists()));
    drop(current);
    drop(reader);
    drop(db);
    Database::open(&t.0).unwrap().check_integrity().unwrap();
}
#[test]
fn replacement_masks_cover_tombstones_suffix_duplicates_shadow_and_pins() {
    verify_window(1, 3, 64, true);
}
#[test]
fn replacement_masks_allow_base_window_and_unmerged_suffix() {
    verify_window(0, 2, 8, false);
}
#[test]
fn replacement_masks_preserve_tombstone_with_no_newer_suffix() {
    verify_window(1, 4, 64, false);
}
#[test]
fn replacement_masks_fall_back_when_previous_dense_cache_is_incomplete() {
    let t = Temp::new();
    let mut db = layout(&t, 64);
    let reader = db.snapshot_reader().unwrap();
    let old = reader.acquire().unwrap();
    {
        let mut c = old.view().mask_cache.lock().unwrap();
        c.entries.clear();
    }
    let before = reader.publication_stats();
    install_window(&mut db, 1, 3);
    assert_eq!(
        reader.publication_stats().mask_full_rebuilds,
        before.mask_full_rebuilds + 1
    );
    let current = reader.acquire().unwrap();
    for id in 0..80 {
        let key = doc(&format!("{id:04}")).key;
        assert_eq!(old.get(&key).unwrap(), current.get(&key).unwrap());
    }
}
/// Overlapping runs (revisions and tombstones of the same keys) and keys
/// shadowed by the active WAL, reopened: the first publication takes the
/// writer's visibility cache built at open (matching the full rebuild bit for
/// bit, asserted in test builds), and with that cache cleared it rebuilds.
#[test]
fn first_publication_after_open_uses_the_writer_visibility_cache() {
    let t = Temp::new();
    {
        let mut db = layout(&t, 64);
        db.set_streamed_wal_layer(true).unwrap();
        let mut document = doc("0001");
        document.text = "active latest".into();
        db.commit(vec![
            Mutation::Put {
                document,
                guard: Guard::Any,
            },
            Mutation::Delete {
                key: doc("0070").key,
                guard: Guard::Any,
            },
            Mutation::Delete {
                key: doc("0005").key,
                guard: Guard::Any,
            },
        ])
        .unwrap();
    }
    let expected = {
        let db = Database::open(&t.0).unwrap();
        assert!(!db.shadow.is_empty() && db.runs.len() == 4);
        (0..80)
            .map(|n| db.get(&doc(&format!("{n:04}")).key).unwrap())
            .collect::<Vec<_>>()
    };
    for cleared in [false, true] {
        let mut db = Database::open(&t.0).unwrap();
        if cleared {
            *db.mask_cache.get_mut().unwrap() = MaskCache::default();
        }
        let reader = db.snapshot_reader().unwrap();
        let stats = reader.publication_stats();
        assert_eq!(stats.mask_writer_cache_publications, u64::from(!cleared));
        assert_eq!(stats.mask_full_rebuilds, u64::from(cleared));
        let view = reader.acquire().unwrap();
        let got = (0..80)
            .map(|n| view.get(&doc(&format!("{n:04}")).key).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(got, expected);
        let mut query = Query::new("shared");
        query.text = "version".into();
        assert_eq!(
            format!(
                "{:?}",
                view.search(&crate::model::exact_count(&query)).unwrap()
            ),
            format!(
                "{:?}",
                db.search(&crate::model::exact_count(&query)).unwrap()
            )
        );
    }
}

/// A merge of more than four runs, and one that leaves out hidden keys,
/// reuse the visibility of the runs before it; a left-out key that nothing
/// newer hides does not.
#[test]
fn replacement_masks_cover_wide_merges_and_dropped_hidden_keys() {
    let t = Temp::new();
    let mut db = layout(&t, 64);
    db.set_revision_reclamation(false);
    for n in 0..4usize {
        let id = db.allocate().unwrap();
        let group = vec![change(n, 5, n == 3), change(80 + n, 5, false)];
        let run = write_run_prepared(
            &t.0,
            id,
            5 + n as u64,
            group.into_iter().map(Ok),
            |_| Ok(()),
        )
        .unwrap();
        db.runs.push(run);
    }
    db.sequence = 8;
    db.count += 3; // 80 to 83 are new, 3 is deleted.
    publish(&t, &mut db);
    let reader = db.snapshot_reader().unwrap();
    let before = reader.publication_stats().mask_full_rebuilds;
    assert_eq!(db.runs.len(), 8);
    install_window(&mut db, 1, 7);
    assert_eq!(db.runs.len(), 3);
    assert_eq!(reader.publication_stats().mask_full_rebuilds, before);
    // The first run again, without its hidden keys, then without a live one.
    for (without, full) in [(vec![0, 1, 2, 3, 5], 0), (vec![0, 1, 2, 3, 5, 9], 1)] {
        let source = db.runs[0].source.clone();
        let id = db.allocate().unwrap();
        let kept = (0..64).filter(|n| !without.contains(n));
        let run = write_run_prepared(
            &t.0,
            id,
            source.sequence,
            kept.map(|n| Ok(change(n, 1, false))),
            |_| Ok(()),
        )
        .unwrap();
        let count = reader.publication_stats().mask_full_rebuilds;
        db.runs[0] = run;
        let _ = db.snapshot_masks(None).unwrap();
        assert_eq!(reader.publication_stats().mask_full_rebuilds, count + full);
    }
}

/// Publishing a merge, a rewrite that drops deletions and one that leaves
/// nothing reads no key: the workers' own passes say where each slot came
/// from. (Test builds compare every such mask with the complete rebuild.)
#[test]
fn a_worker_replacement_is_published_without_reading_keys() {
    let t = Temp::new();
    let mut db = layout(&t, 64);
    db.set_revision_reclamation(false);
    let reader = db.snapshot_reader().unwrap();
    let replaced = |db: &mut Database, job: Job| {
        let before = reader.publication_stats();
        assert!(db.install(job).unwrap());
        let after = reader.publication_stats();
        assert_eq!(after.mask_full_rebuilds, before.mask_full_rebuilds);
        assert_eq!(after.mask_keys_scanned, before.mask_keys_scanned);
        assert_eq!(
            after.mask_incremental_publications,
            before.mask_incremental_publications + 1
        );
        let view = reader.acquire().unwrap();
        for id in 0..80 {
            let key = doc(&format!("{id:04}")).key;
            assert_eq!(view.get(&key).unwrap(), db.get(&key).unwrap());
        }
    };
    // Runs 1 and 2 share keys, a deletion among them; run 3 hides some.
    let job = db.spawn_merge((1, 3), Lane::Large).unwrap();
    replaced(&mut db, job);
    assert_eq!(db.runs.len(), 3);
    // A run of deletions, half of them of keys that no older run has.
    let id = db.allocate().unwrap();
    let group = (0..600).map(|n| Ok(change(if n < 8 { 10 + n } else { 200 + n }, 5, true)));
    let run = write_run_prepared(&t.0, id, 5, group, |_| Ok(())).unwrap();
    db.runs.push(run);
    // And one whose only record the next run hides.
    for sequence in [6, 7] {
        let id = db.allocate().unwrap();
        let group = [Ok(change(900, sequence, false))];
        db.runs
            .push(write_run_prepared(&t.0, id, sequence, group.into_iter(), |_| Ok(())).unwrap());
    }
    db.sequence = 7;
    db.count = db.count + 1 - 8;
    publish(&t, &mut db);
    db.refresh_snapshots().unwrap();
    let mut rewritten = 0;
    while db.start_revision_reclamation().unwrap() {
        let runs = db.runs.len();
        let job = db.job.take().unwrap();
        replaced(&mut db, job);
        rewritten += 1;
        assert!(db.runs.len() <= runs && rewritten < 8);
    }
    assert!(rewritten >= 2, "{rewritten}");
    drop(reader);
    drop(db);
    Database::open(&t.0).unwrap().check_integrity().unwrap();
}

/// What a worker says is used only when it fits: a left-out slot that nothing
/// hides, a slot too many or too few leaves it to the key comparison.
#[test]
fn origins_that_do_not_fit_are_not_used() {
    let t = Temp::new();
    let db = layout(&t, 64);
    let inputs = &db.runs[..1];
    let none = [vec![0u64]];
    let all = |skip: &[u32]| {
        let mut o = Origins::new(inputs);
        (0..64)
            .filter(|n| !skip.contains(n))
            .for_each(|n| o.keep(0, n));
        o
    };
    let old = [vec![0b1010u64]];
    assert_eq!(all(&[]).carry(inputs, &old, 64), Some(vec![0b1010]));
    assert_eq!(all(&[1]).carry(inputs, &old, 63), Some(vec![0b100]));
    assert_eq!(all(&[1]).carry(inputs, &none, 63), None);
    assert_eq!(all(&[2]).carry(inputs, &old, 63), None);
    assert_eq!(all(&[]).carry(inputs, &old, 63), None);
    assert_eq!(all(&[]).carry(&db.runs[..2], &old, 64), None);
    let mut twice = all(&[1]);
    twice.keep(0, 5);
    assert_eq!(twice.carry(inputs, &old, 64), None);
}
