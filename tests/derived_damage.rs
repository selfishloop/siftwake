//! A damaged derived cache file (`*.idx` beside a run) is never the source
//! of truth: open and every search still answer as with sound caches, a
//! damaged cache is never reported as a corrupt database, and maintenance
//! replaces it.
use serde_json::json;
use siftwake::{Database, Document, Guard, Key, Match, Mutation, Options, Query, Sort, SortOrder};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("siftwake-damage-{name}-{}", std::process::id()));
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

const WORDS: &[&str] = &[
    "kendisine",
    "çıkacağını",
    "ışık",
    "ormanların",
    "olduğu",
    "büyük",
    "ve",
    "zafer",
    "güzeli",
    "istanbul",
    "kartal",
    "talep",
    "deniz",
    "kitaplarımızdan",
];
const TERMS: &[&str] = &[
    "kendi",
    "ışık",
    "tal",
    "ve",
    "olduğu büyük",
    "deniz kartal",
    "zzz",
];

fn options() -> Options {
    Options {
        sorted_fields: vec!["mtime".into(), "size".into()],
        ..Default::default()
    }
}

fn put(n: u64, seed: &mut u64) -> Mutation {
    let mut next = || {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*seed >> 33) as usize
    };
    let text: Vec<&str> = (0..8).map(|_| WORDS[next() % WORDS.len()]).collect();
    let mut fields = BTreeMap::new();
    fields.insert("mtime".into(), json!((next() % 500) as i64));
    fields.insert("size".into(), json!((next() % 300) as i64));
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", &format!("{n:04}")),
            title: String::new(),
            text: text.join(" "),
            fields,
            links: vec![],
        },
        guard: Guard::Any,
    }
}

/// Two runs with every cache on disk.
fn populate(dir: &Path) {
    let mut db = Database::open_with_options(dir, options()).unwrap();
    let mut seed = 7;
    for batch in 0..2u64 {
        db.commit(
            (0..300)
                .map(|n| put(batch * 300 + n, &mut seed))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        db.flush().unwrap();
    }
    db.wait_for_derived_indexes().unwrap();
}

type Answers = Vec<(String, Vec<String>)>;

fn answers(db: &Database) -> siftwake::Result<Answers> {
    let mut out = Vec::new();
    for term in TERMS {
        for matching in [Match::Word, Match::Prefix, Match::Substring] {
            for sort in [
                Sort::Key,
                Sort::field("mtime", SortOrder::Desc),
                Sort::field("size", SortOrder::Asc),
            ] {
                let mut q = Query::new("shared");
                q.collection = Some("files".into());
                q.text = (*term).into();
                q.limit = 20;
                q.matching = matching;
                q.sort = sort.clone();
                let ids = db.search(&q)?.hits.into_iter().map(|h| h.key.id).collect();
                out.push((format!("{term:?} {matching:?} {sort:?}"), ids));
            }
        }
    }
    Ok(out)
}

fn derived(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().into_owned();
            n.starts_with("run-")
                && (n.ends_with(".words.idx")
                    || n.ends_with(".grams.idx")
                    || n.ends_with(".order.idx")
                    || n.contains(".sort-"))
        })
        .collect();
    files.sort();
    files
}

/// Every derived cache kind, damaged in its header, its middle and its last
/// byte: same answers, no error, and maintenance writes a sound file again.
#[test]
fn damaged_derived_caches_answer_as_sound_ones_and_are_rebuilt() {
    let reference = Temp::new("ref");
    populate(&reference.0);
    let want = answers(&Database::open_with_options(&reference.0, options()).unwrap()).unwrap();
    let files = derived(&reference.0);
    let kinds = |suffix: &str| {
        files
            .iter()
            .filter(|p| p.to_string_lossy().contains(suffix))
            .count()
    };
    assert!(kinds(".words.idx") > 0 && kinds(".order.idx") > 0 && kinds(".sort-") > 0);
    let mut failures = Vec::new();
    for index in 0..files.len() {
        for place in 0..3 {
            // Each case on a fresh copy of the same database.
            let t = Temp::new(&format!("case-{index}-{place}"));
            populate(&t.0);
            let file = &derived(&t.0)[index];
            let sound = fs::read(file).unwrap();
            let at = [20, sound.len() / 2, sound.len() - 1][place];
            let mut bad = sound.clone();
            bad[at] ^= 0x5a;
            fs::write(file, &bad).unwrap();
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let label = format!("{name} byte {at}/{}", sound.len());
            let mut db = match Database::open_with_options(&t.0, options()) {
                Err(e) => {
                    failures.push(format!("{label}: open {e}"));
                    continue;
                }
                Ok(db) => db,
            };
            match answers(&db) {
                Err(e) => failures.push(format!("{label}: search {e}")),
                Ok(got) if got != want => {
                    let q = &got.iter().zip(&want).find(|(a, b)| a != b).unwrap().0.0;
                    failures.push(format!("{label}: wrong answer {q}"));
                }
                Ok(_) => {}
            }
            if let Err(e) = db
                .maintain_idle()
                .and_then(|_| db.wait_for_derived_indexes())
            {
                failures.push(format!("{label}: maintain {e}"));
            }
            drop(db);
            let db = Database::open_with_options(&t.0, options()).unwrap();
            match answers(&db) {
                Ok(got) if got == want => {}
                other => failures.push(format!(
                    "{label}: after maintenance {}",
                    other.err().map_or("wrong answer".into(), |e| e.to_string())
                )),
            }
            if derived(&t.0).iter().any(|f| fs::read(f).unwrap() == bad) {
                failures.push(format!("{label}: damaged file still in place"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Host ticks alone, no search: the background check finds a damaged
/// words, grams or order cache, reports the run as damaged and rebuilds it
/// before Idle.
#[test]
fn host_ticks_find_and_rebuild_damage_before_any_search() {
    use siftwake::MaintenanceStep;
    use std::time::Duration;
    let reference = Temp::new("tick-ref");
    populate(&reference.0);
    let want = answers(&Database::open_with_options(&reference.0, options()).unwrap()).unwrap();
    let count = derived(&reference.0).len();
    let mut checked = 0;
    for index in 0..count {
        let t = Temp::new(&format!("tick-{index}"));
        populate(&t.0);
        let file = derived(&t.0)[index].clone();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        // Field caches are fully checked when loaded.
        if name.contains(".sort-") {
            continue;
        }
        let sound = fs::read(&file).unwrap();
        let mut bad = sound.clone();
        bad[sound.len() / 2] ^= 0x5a;
        fs::write(&file, &bad).unwrap();
        let mut db = Database::open_with_options(&t.0, options()).unwrap();
        assert_eq!(db.damaged_index_runs(), 0, "{name}: known before a check");
        let mut seen = 0;
        let started = std::time::Instant::now();
        loop {
            let step = db.poll_maintenance(Duration::from_millis(50)).unwrap();
            seen = seen.max(db.damaged_index_runs());
            assert!(
                started.elapsed() < Duration::from_secs(120),
                "{name}: maintenance never idle"
            );
            match step {
                MaintenanceStep::Idle => break,
                // A worker builds the cache: the host polls again later.
                MaintenanceStep::Pending => std::thread::sleep(Duration::from_millis(5)),
                MaintenanceStep::Progressed => {}
            }
        }
        assert_eq!(seen, 1, "{name}: damage found by ticks");
        assert_eq!(db.damaged_index_runs(), 0, "{name}: rebuilt before Idle");
        assert_eq!(answers(&db).unwrap(), want, "{name}");
        assert!(
            derived(&t.0).iter().all(|f| fs::read(f).unwrap() != bad),
            "{name}: damaged file still in place"
        );
        checked += 1;
    }
    assert!(checked >= 4, "{checked} caches checked");
}
