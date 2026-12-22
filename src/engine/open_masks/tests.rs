use super::*;
use crate::StoredDocument;
use crate::engine::{remember_delta_key, write_run_prepared};
use crate::format::Change;
use crate::reclaim::tests::{Temp, doc};

fn random(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn key_id(id: u64) -> String {
    format!("{id:04}")
}

fn run_keys(n: u64, state: &mut u64) -> BTreeSet<u64> {
    match n {
        // Three dense runs repeat the same keys across two 64-slot boundaries.
        1..=3 => (0..130).collect(),
        4 => BTreeSet::new(),
        5 => BTreeSet::from([64]),
        // Include a disjoint range and a range that touches an endpoint.
        6 => (200..270).collect(),
        7 => BTreeSet::from([269, 300]),
        _ => (0..random(state) % 48)
            .map(|_| random(state) % 350)
            .collect(),
    }
}

fn reference_mask(runs: &[Run], n: usize) -> Vec<u64> {
    let index = &runs[n].index;
    let mut mask = vec![0; index.len().div_ceil(64)];
    for newer in &runs[n + 1..] {
        index.hide_keys(&newer.index, &mut mask).unwrap();
    }
    mask
}

fn compare(
    runs: &[Run],
    masks: &[Vec<u64>],
    reference: &[Vec<u64>],
    shadow: &BTreeSet<DeltaKey>,
    seed: u64,
) -> (MaskCache, usize) {
    let mut reference_cache = MaskCache::default();
    let mut sweep_cache = MaskCache::default();
    let mut count = 0;
    let newest = runs.last().unwrap().source.id;
    for (n, (run, mut mask)) in runs.iter().zip(masks.iter().cloned()).enumerate() {
        let context = (seed, runs.len(), n, shadow.len());
        let mut expected = reference[n].clone();
        assert_eq!(mask, expected, "base bitmap {context:?}");

        reference_cache.remember(run.source.id, newest, false, &expected);
        for key in shadow {
            if let Some(slot) = run.index.find(key).unwrap() {
                expected[slot as usize / 64] |= 1 << (slot % 64);
            }
        }
        let visible = finish(run, newest, &mut mask, shadow, &mut sweep_cache).unwrap();
        assert_eq!(mask, expected, "WAL shadow bitmap {context:?}");
        assert_eq!(
            visible,
            run.index.visible_count(&expected).unwrap(),
            "visible count {context:?}"
        );
        count += visible;
    }
    assert_eq!(sweep_cache, reference_cache);
    (reference_cache, count)
}

#[test]
fn sorted_sweep_matches_pairwise_visibility_for_one_to_sixty_runs() {
    for seed in [0xe3ab_9c41_74d2_1703, 0x9df5_6ba1_4ee2_1d77] {
        let mut state = seed;
        let temp = Temp::new();
        let runs: Vec<_> = (1..=60)
            .map(|n| {
                let changes: Vec<_> = run_keys(n, &mut state)
                    .into_iter()
                    .map(|id| {
                        let document = doc(&key_id(id));
                        let deleted = (n == 3 && id == 63)
                            || (n == 5 && id == 64)
                            || (n > 7 && random(&mut state).is_multiple_of(5));
                        Ok(if deleted {
                            Change::Delete { key: document.key }
                        } else {
                            Change::Put {
                                stored: StoredDocument {
                                    document,
                                    version: n,
                                },
                            }
                        })
                    })
                    .collect();
                write_run_prepared(&temp.0, n, n, changes.into_iter(), |_| Ok(())).unwrap()
            })
            .collect();

        assert!(runs[0].index.memory_layout(1).paged_root_capacity_bytes > 0);
        assert_eq!(runs[3].index.len(), 0);
        assert_eq!(runs[4].index.len(), 1);
        assert!(runs[2].index.deleted(63));
        assert!(runs[4].index.deleted(0));

        let mut shadow = BTreeSet::new();
        for id in [0, 62, 63, 64, 127, 128, 129, 269, 300, 999] {
            remember_delta_key(&mut shadow, &doc(&key_id(id)).key);
        }
        for _ in 0..20 {
            let id = random(&mut state) % 350;
            remember_delta_key(&mut shadow, &doc(&key_id(id)).key);
        }
        let mut reference: Vec<Vec<u64>> = Vec::new();
        for (n, newer) in runs.iter().enumerate() {
            // Appending the new run adds exactly one hide_keys call to each
            // older mask. Reuse the existing pairwise prefix for the oracle.
            for (older, mask) in runs[..n].iter().zip(&mut reference) {
                older.index.hide_keys(&newer.index, mask).unwrap();
            }
            reference.push(vec![0; newer.index.len().div_ceil(64)]);
            let prefix = &runs[..=n];
            let masks = sweep(prefix).unwrap();
            compare(prefix, &masks, &reference, &BTreeSet::new(), seed);
            compare(prefix, &masks, &reference, &shadow, seed);
        }
        for subset in [&runs[3..4], &runs[5..7], &runs[..]] {
            let reference: Vec<_> = (0..subset.len())
                .map(|n| reference_mask(subset, n))
                .collect();
            let masks = sweep(subset).unwrap();
            let expected = compare(subset, &masks, &reference, &shadow, seed);
            assert_eq!(build(subset, &shadow).unwrap(), expected);
        }
    }
}

/// 64 KiB used to be the limit for all masks together. Past it every search
/// looked up every key of every newer run again.
#[test]
fn large_masks_are_kept_at_no_more_than_one_bit_per_record() {
    let mut cache = MaskCache::default();
    let mut masks = vec![];
    for source in 0..300u64 {
        let every = [1, 3, 100, 5000][source as usize % 4];
        let mut mask = vec![0u64; 16 * 1024];
        for slot in (0..mask.len() * 64).step_by(every) {
            hide(&mut mask, slot as u32);
        }
        cache.remember(source, 300, false, &mask);
        masks.push(mask);
    }
    for (source, expected) in masks.iter().enumerate() {
        let mut mask = vec![0u64; expected.len()];
        assert_eq!(cache.apply(source as u64, &mut mask), Some((300, false)));
        assert!(mask == *expected, "mask {source}");
    }
    for entry in &cache.entries {
        let bytes = match &entry.mask {
            crate::engine::HiddenMask::Sparse(ids) => ids.len() * 4,
            crate::engine::HiddenMask::Dense(bits) => bits.len() * 8,
        };
        assert!(bytes <= 128 * 1024);
    }
}

/// Commits, flushes and merges keep the masks of the writer and extend them.
/// They must equal masks made from nothing after every step.
#[test]
fn kept_masks_match_new_ones_through_commits_and_merges() {
    use crate::{Database, Guard, Mutation};
    for (seed, light, snapshots) in [
        (0x51a7_u64, false, false),
        (0x99d3, false, true),
        (0x1b0f, true, false),
        (0x7c21, true, true),
    ] {
        let mut state = seed;
        let temp = Temp::new();
        let mut db = Database::open(&temp.0).unwrap();
        db.set_streamed_wal_layer(light).unwrap();
        let reader = snapshots.then(|| db.snapshot_reader().unwrap());
        let (mut extended, mut merges, mut before) = (0, 0, vec![]);
        for step in 0..150 {
            let ids: BTreeSet<_> = (0..1 + random(&mut state) % 40)
                .map(|_| random(&mut state) % 400)
                .collect();
            let changes: Vec<_> = ids
                .into_iter()
                .map(|id| {
                    let document = doc(&key_id(id));
                    let guard = Guard::Any;
                    if random(&mut state).is_multiple_of(4) {
                        let key = document.key;
                        Mutation::Delete { key, guard }
                    } else {
                        Mutation::Put { document, guard }
                    }
                })
                .collect();
            db.commit(changes).unwrap();
            if light && random(&mut state).is_multiple_of(5) {
                db.flush().unwrap();
            }
            match random(&mut state) % 6 {
                0 => db.maintain_idle().map(|_| ()).unwrap(),
                1 | 2 => db
                    .poll_maintenance(std::time::Duration::from_millis(5))
                    .map(|_| ())
                    .unwrap(),
                _ => {}
            }
            let now: Vec<_> = db.runs.iter().map(|r| r.source.id).collect();
            merges += usize::from(!now.starts_with(&before));
            before = now;
            // Leave some steps out, so that masks fall several runs behind.
            if random(&mut state).is_multiple_of(3) {
                continue;
            }
            let views = reader.as_ref().map(|r| r.acquire().unwrap());
            for db in views.iter().map(|v| v.view()).chain([&db]) {
                for n in 0..db.runs.len() {
                    let kept = db.mask_cache.lock().unwrap().entries.clone();
                    let newest = db.runs.last().unwrap().source.id;
                    extended += usize::from(
                        kept.iter()
                            .any(|e| e.source == db.runs[n].source.id && e.through != newest),
                    );
                    let got = db.first_mask(n).unwrap();
                    let again = db.first_mask(n).unwrap();
                    *db.mask_cache.lock().unwrap() = MaskCache::default();
                    let new = db.first_mask(n).unwrap();
                    assert!(got == new && again == new, "{seed:x} step {step} run {n}");
                    let mut mask = vec![0; new.len()];
                    let mut cache = db.mask_cache.lock().unwrap();
                    let (through, _) = cache.apply(db.runs[n].source.id, &mut mask).unwrap();
                    assert_eq!(through, newest);
                    cache.entries = kept;
                    drop(cache);
                    db.first_mask(n).unwrap();
                }
            }
        }
        assert!(extended > 20 && merges > 5, "{seed:x} {extended} {merges}");
    }
}
