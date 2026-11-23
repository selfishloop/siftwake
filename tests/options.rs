//! Open-time options: check modes, invalid combinations, settings taking
//! effect from `Options`, and the single `commit` accepting every input form.
use siftwake::{Check, Count, Database, Document, Error, Guard, Key, Mutation, Options, Query};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "siftwake-options-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn put(id: usize, text: &str) -> Mutation {
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", &format!("{id:04}")),
            title: String::new(),
            text: text.into(),
            fields: BTreeMap::new(),
            links: vec![],
        },
        guard: Guard::Any,
    }
}

fn ids(db: &Database, text: &str) -> (usize, Vec<String>) {
    let mut q = Query::new("shared");
    q.text = text.into();
    q.limit = 1000;
    q.count = Count::Exact;
    let page = db.search(&q).unwrap();
    (
        page.total.count(),
        page.hits.into_iter().map(|d| d.document.key.id).collect(),
    )
}

fn with(check: Check) -> Options {
    Options {
        check,
        ..Options::default()
    }
}

#[test]
fn every_check_mode_opens_the_same_data() {
    let t = Temp::new();
    {
        let mut db = Database::open(&t.0).unwrap();
        db.commit((0..30).map(|n| put(n, "kartal zeytin"))).unwrap();
        db.flush().unwrap();
        db.commit(vec![put(30, "kartal")]).unwrap();
        db.maintain_idle().unwrap();
    }
    let want = ids(&Database::open(&t.0).unwrap(), "kartal");
    assert_eq!(want.0, 31);
    let mut modes = vec![with(Check::Strict), with(Check::Deferred)];
    modes.push(Options {
        record_reads: true,
        ..with(Check::Deferred)
    });
    if cfg!(feature = "sealed-open") {
        modes.push(with(Check::Sealed));
    }
    for options in modes {
        let label = format!("{:?} record_reads={}", options.check, options.record_reads);
        let db = Database::open_with_options(&t.0, options).unwrap();
        assert_eq!(ids(&db, "kartal"), want, "{label}");
    }
}

#[test]
fn invalid_option_combinations_are_refused() {
    let t = Temp::new();
    for check in [Check::Strict, Check::Sealed] {
        let options = Options {
            record_reads: true,
            ..with(check)
        };
        assert!(
            matches!(
                Database::open_with_options(&t.0, options),
                Err(Error::Invalid(_))
            ),
            "record_reads with {check:?}"
        );
    }
    let sealed = Database::open_with_options(&t.0, with(Check::Sealed));
    if cfg!(feature = "sealed-open") {
        assert!(sealed.is_ok());
    } else {
        assert!(matches!(sealed, Err(Error::Invalid(_))));
    }
    let delta = Options {
        max_delta_keys: 0,
        ..Options::default()
    };
    assert!(matches!(
        Database::open_with_options(&t.0, delta),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn the_default_check_follows_the_build() {
    let want = if cfg!(feature = "sealed-open") {
        Check::Sealed
    } else {
        Check::Strict
    };
    assert_eq!(Options::default().check, want);
    let o = Options::default();
    assert!(
        !o.record_reads && o.derived_indexes && o.revision_reclamation && !o.streamed_wal_layer
    );
}

#[cfg(feature = "word-dictionary")]
#[test]
fn derived_indexes_off_at_open_writes_no_caches() {
    let t = Temp::new();
    let options = || Options {
        derived_indexes: false,
        ..Options::default()
    };
    let mut db = Database::open_with_options(&t.0, options()).unwrap();
    for round in 0..3 {
        db.commit((0..40).map(|n| put(round * 40 + n, "kartal")))
            .unwrap();
        db.flush().unwrap();
    }
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    let stats = db.stats().unwrap();
    assert_eq!(stats.word_index_bytes + stats.order_index_bytes, 0);
    assert!(!fs::read_dir(&t.0).unwrap().any(|e| {
        let name = e.unwrap().file_name().into_string().unwrap();
        name.ends_with(".words.idx") || name.ends_with(".order.idx")
    }));
    assert_eq!(ids(&db, "kartal").0, 120);
    drop(db);
    // The default later builds them for the same runs.
    let mut db = Database::open(&t.0).unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    assert!(db.stats().unwrap().word_index_bytes > 0);
    assert_eq!(ids(&db, "kartal").0, 120);
}

#[test]
fn commit_takes_vectors_iterators_and_results() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    let a = db.commit(vec![put(1, "bir")]).unwrap();
    let b = db.commit((2..4).map(|n| put(n, "iki"))).unwrap();
    let c = db
        .commit((4..6).map(|n| Ok::<_, Error>(put(n, "uc"))))
        .unwrap();
    assert!(a < b && b < c);
    // An Err item aborts the whole commit: nothing of it becomes visible.
    let failed = db.commit([
        Ok(put(10, "yok")),
        Err(Error::Invalid("stop".into())),
        Ok(put(11, "yok")),
    ]);
    assert!(matches!(failed, Err(Error::Invalid(_))));
    assert_eq!(ids(&db, "yok").0, 0);
    assert_eq!(db.stats().unwrap().sequence, c);
    drop(db);
    let db = Database::open(&t.0).unwrap();
    assert_eq!(ids(&db, "bir").1, ["0001"]);
    assert_eq!(ids(&db, "iki").1, ["0002", "0003"]);
    assert_eq!(ids(&db, "uc").1, ["0004", "0005"]);
    assert_eq!(ids(&db, "yok").0, 0);
}

/// The streamed path of `commit` and the owned path left in `diag` store
/// the same documents.
#[cfg(feature = "bounded-engine")]
#[test]
fn streamed_and_owned_commits_store_the_same_documents() {
    use siftwake::diag::DiagnosticWrite;
    let (s, o) = (Temp::new(), Temp::new());
    let batch = |round: usize| -> Vec<Mutation> {
        (0..200)
            .map(|n| {
                put(
                    (round * 97 + n) % 300,
                    &format!("kartal r{round} n{}", n % 7),
                )
            })
            .collect()
    };
    let mut streamed = Database::open(&s.0).unwrap();
    let mut owned = Database::open(&o.0).unwrap();
    for round in 0..4 {
        streamed.commit(batch(round)).unwrap();
        owned.commit_owned(batch(round)).unwrap();
        if round == 1 {
            streamed.flush().unwrap();
            owned.flush().unwrap();
        }
    }
    for text in ["kartal", "r3", "n5", "r0 n1"] {
        assert_eq!(ids(&streamed, text), ids(&owned, text), "{text}");
    }
    assert_eq!(
        streamed.stats().unwrap().sequence,
        owned.stats().unwrap().sequence
    );
}
