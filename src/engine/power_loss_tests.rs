//! Power loss: every folder state the recorder derives (see
//! `durable::recorder`) opens, holds every acknowledged transaction, has the
//! one in flight whole or not at all, and goes on working.
use super::*;
use crate::durable::recorder::{self, Names, State};
use crate::reclaim::tests::Temp;
use crate::{Document, Guard, Mutation, Query};

const STATES: usize = 100;
pub(super) type Model = BTreeMap<String, Document>;

pub(super) fn key(n: usize) -> Key {
    Key::new("shared", "texts", &format!("{n:03}"))
}
pub(super) fn put(n: usize, revision: usize, words: usize) -> Mutation {
    Mutation::Put {
        document: Document {
            key: key(n),
            title: format!("Başlık {n}"),
            text: format!(
                "belge{n} sürüm{revision} {}",
                "kitaplarımızdan deniz ".repeat(words)
            ),
            fields: BTreeMap::from([("mtime".into(), serde_json::json!(revision))]),
            links: Vec::new(),
        },
        guard: Guard::Any,
    }
}
pub(super) fn delete(n: usize) -> Mutation {
    Mutation::Delete {
        key: key(n),
        guard: Guard::Any,
    }
}

/// A step of the workload; the recorder's transaction count follows commits.
pub(super) enum Step {
    Commit(Vec<Mutation>),
    Maintain,
    Reopen,
}

struct Case {
    options: Options,
    names: Names,
    ignored: Option<&'static str>,
    steps: Vec<Step>,
}

pub(super) fn models(steps: &[Step]) -> Vec<Model> {
    let mut models = vec![Model::new()];
    for step in steps {
        let Step::Commit(mutations) = step else {
            continue;
        };
        let mut next = models.last().unwrap().clone();
        for mutation in mutations {
            match mutation {
                Mutation::Put { document, .. } => {
                    next.insert(document.key.id.clone(), document.clone());
                }
                Mutation::Delete { key, .. } => {
                    next.remove(&key.id);
                }
            }
        }
        models.push(next);
    }
    models
}

/// Runs the workload under the recorder and returns the states.
fn record(case: Case) -> (Vec<Model>, Vec<State>, usize) {
    let models = models(&case.steps);
    let temp = Temp::new();
    std::fs::create_dir_all(&temp.0).unwrap();
    let dir = temp.0.canonicalize().unwrap();
    recorder::start(&dir, case.names, case.ignored);
    let open = || Database::open_with_options(&dir, case.options.clone()).unwrap();
    let mut db = Some(open());
    for step in case.steps {
        match step {
            Step::Commit(mutations) => {
                recorder::transaction(&dir, true);
                db.as_mut().unwrap().commit(mutations).unwrap();
                recorder::transaction(&dir, false);
            }
            Step::Maintain => {
                db.as_mut().unwrap().maintain_idle().unwrap();
            }
            Step::Reopen => {
                db.take();
                db = Some(open());
            }
        }
    }
    drop(db);
    let recorded = recorder::finish(&dir);
    (models, recorded.states, recorded.points)
}

pub(super) fn contents(db: &Database) -> Result<Model> {
    let mut found = Model::new();
    for n in 0..40 {
        if let Some(stored) = db.get(&key(n))? {
            found.insert(stored.document.key.id.clone(), stored.document);
        }
    }
    Ok(found)
}

pub(super) fn searches(db: &Database, model: &Model) -> std::result::Result<(), String> {
    for (term, mode) in [
        ("kitap", crate::Match::Prefix),
        ("belge7", crate::Match::Word),
        ("imizda", crate::Match::Substring),
    ] {
        let mut q = Query::new("shared");
        q.text = term.into();
        q.matching = mode;
        q.count = crate::Count::Exact;
        let page = db.search(&q).map_err(|e| format!("search {term}: {e}"))?;
        let found: Vec<_> = page.hits.iter().map(|h| h.key.id.clone()).collect();
        let expected: Vec<_> = model
            .iter()
            .filter(|(_, d)| term != "belge7" || d.text.starts_with("belge7 "))
            .map(|(id, _)| id.clone())
            .collect();
        if found != expected {
            return Err(format!("search {term}: {found:?}, expected {expected:?}"));
        }
    }
    Ok(())
}

fn verify(
    state: &State,
    models: &[Model],
    options: &Options,
    strict: bool,
) -> std::result::Result<(), String> {
    let temp = Temp::new();
    std::fs::create_dir_all(&temp.0).unwrap();
    for (name, bytes) in &state.files {
        std::fs::write(temp.0.join(name), bytes.as_slice()).unwrap();
    }
    let options = Options {
        check: if strict {
            crate::Check::Strict
        } else {
            crate::Check::Sealed
        },
        ..options.clone()
    };
    let mut db =
        Database::open_with_options(&temp.0, options.clone()).map_err(|e| format!("open: {e}"))?;
    let found = contents(&db).map_err(|e| format!("read: {e}"))?;
    let before = &models[state.acknowledged];
    let after = state.in_flight.then(|| &models[state.acknowledged + 1]);
    if &found != before && Some(&found) != after {
        return Err(format!(
            "documents {:?}, acknowledged {:?}",
            found.keys().collect::<Vec<_>>(),
            before.keys().collect::<Vec<_>>()
        ));
    }
    searches(&db, &found)?;
    // The folder takes writes, maintenance and another open.
    db.commit([put(39, 99, 3)])
        .map_err(|e| format!("commit: {e}"))?;
    db.maintain_idle().map_err(|e| format!("maintain: {e}"))?;
    drop(db);
    let db = Database::open_with_options(&temp.0, options).map_err(|e| format!("reopen: {e}"))?;
    db.check_integrity()
        .map_err(|e| format!("integrity: {e}"))?;
    let again = contents(&db).map_err(|e| format!("second read: {e}"))?;
    if again.len() != found.len() + usize::from(!found.contains_key("039")) {
        return Err("documents changed after the reopen".into());
    }
    searches(&db, &again)
}

/// Failures by kind with their count and first point. Opens every `step`th
/// state so that about `STATES` are opened; `FDB_POWER_LOSS_ALL` opens all.
fn run(case: Case) -> BTreeMap<String, (usize, String)> {
    let options = case.options.clone();
    let label = format!("{:?}", case.names);
    let (models, mut states, points) = record(case);
    let found = states.len();
    if std::env::var_os("FDB_POWER_LOSS_ALL").is_none() {
        // The first states are those of the creation: all of them are kept.
        let step = found.div_ceil(STATES).max(1);
        let mut n = 0;
        states.retain(|s| {
            n += 1;
            s.acknowledged == 0 || n % step == 0
        });
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(BTreeMap::<String, (usize, String)>::new());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                loop {
                    let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(state) = states.get(n) else { break };
                    if let Err(e) = verify(state, &models, &options, n % 2 == 1) {
                        let mut failures = failures.lock().unwrap();
                        let entry = failures.entry(e).or_insert((0, state.point.clone()));
                        entry.0 += 1;
                    }
                }
            });
        }
    });
    println!(
        "{label}: {points} points, {} of {found} states",
        states.len()
    );
    failures.into_inner().unwrap()
}

pub(super) fn ordinary() -> Vec<Step> {
    vec![
        Step::Commit((0..12).map(|n| put(n, 1, 4)).collect()),
        Step::Commit((6..16).map(|n| put(n, 2, 40)).collect()),
        Step::Commit(vec![delete(3), delete(7), put(20, 1, 4)]),
        Step::Maintain,
        Step::Commit(vec![put(1, 3, 4)]),
        Step::Commit(vec![put(2, 3, 4), delete(20)]),
        Step::Reopen,
        Step::Commit((4..9).map(|n| put(n, 4, 4)).collect()),
        Step::Commit(vec![delete(10)]),
        Step::Maintain,
        Step::Commit(vec![put(30, 5, 4)]),
    ]
}

fn assert_clean(case: Case) {
    let failures = run(case);
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn power_loss_on_any_journaled_file_system_keeps_acknowledged_commits() {
    let _runs = super::streamed::RunCommits::new();
    assert_clean(Case {
        options: Options::default(),
        names: Names::Journal,
        ignored: None,
        steps: ordinary(),
    });
}

#[test]
fn power_loss_with_unordered_names_keeps_acknowledged_commits() {
    let _runs = super::streamed::RunCommits::new();
    assert_clean(Case {
        options: Options::default(),
        names: Names::Posix,
        ignored: None,
        steps: ordinary(),
    });
}

#[test]
fn power_loss_with_the_light_wal_layer_keeps_acknowledged_commits() {
    for names in [Names::Journal, Names::Posix] {
        assert_clean(Case {
            options: Options::with_delta_limits(6, 16 * 1024 * 1024),
            names,
            ignored: None,
            steps: ordinary(),
        });
    }
}

/// Commits written as several runs, some merged before the publication.
#[test]
fn power_loss_during_commits_of_many_parts_keeps_them_whole() {
    let _runs = super::streamed::RunCommits::new();
    super::streamed::with_part_rows(2, || {
        for names in [Names::Journal, Names::Posix] {
            assert_clean(Case {
                options: Options::default(),
                names,
                ignored: None,
                steps: ordinary(),
            });
        }
    });
}

#[test]
fn power_loss_around_a_large_document_keeps_acknowledged_commits() {
    let _runs = super::streamed::RunCommits::new();
    assert_clean(Case {
        options: Options::default(),
        names: Names::Journal,
        ignored: None,
        steps: vec![
            Step::Commit(vec![put(0, 1, 4), put(1, 1, 4)]),
            Step::Commit(vec![put(2, 1, 400_000)]),
            Step::Commit(vec![put(1, 2, 4)]),
            Step::Maintain,
        ],
    });
}

/// The recorder sees a sync that is missing: without the one of a run's
/// source the same workload loses acknowledged documents.
#[test]
fn the_power_loss_model_finds_a_missing_sync() {
    let _runs = super::streamed::RunCommits::new();
    for ignored in [".swdb", ".pending"] {
        let failures = run(Case {
            options: Options::default(),
            names: Names::Journal,
            ignored: Some(ignored),
            steps: ordinary(),
        });
        assert!(
            failures.keys().any(|e| !e.contains("publication marker")),
            "{ignored}: {failures:?}"
        );
    }
}
