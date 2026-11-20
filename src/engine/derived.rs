//! Experimental background generation of per-run derived caches (word
//! dictionary, mtime order) after flush and merge.
//!
//! A worker reads one immutable run through its shared index, writes the
//! missing cache files and opens a fresh handle for the same run with the
//! caches attached. The writer installs that handle only if the run is still
//! live; existing snapshots keep their old handle, so one query never sees
//! its candidate and verification choice change. Commits never wait.
use super::*;

pub(super) struct Job {
    source: Source,
    handle: JoinHandle<Result<Run>>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) job: Option<Job>,
    /// Runs whose caches could not be prepared; not retried in this handle.
    pub(super) skipped: std::collections::BTreeSet<u64>,
    pub(super) disabled: bool,
}

fn missing(run: &Run) -> bool {
    if run.source.kind != Kind::Run || run.deferred.is_some() {
        return false;
    }
    #[cfg(feature = "experimental-mtime-order")]
    if run.index.order_bytes().is_none() {
        return true;
    }
    run.index.word_bytes().is_none()
}

fn build(dir: PathBuf, source: Source, index: Arc<DiskIndex>) -> Result<Run> {
    let binding = word_binding(&source, &index);
    let words = source.path(&dir, crate::segment::words::SUFFIX);
    if index.word_bytes().is_none()
        && crate::segment::words::WordIndex::load(&words, binding).is_err()
    {
        index.build_words(&words, binding)?;
    }
    #[cfg(feature = "experimental-mtime-order")]
    {
        let order = source.path(&dir, crate::segment::order::SUFFIX);
        if index.order_bytes().is_none()
            && crate::segment::order::OrderIndex::load(&order, binding).is_err()
        {
            index.build_order(&order, binding)?;
        }
    }
    #[cfg(test)]
    if let Some(marker) = std::env::var_os("FDB_TEST_DERIVED_MARKER") {
        std::fs::write(marker, "built")?;
        loop {
            std::thread::park();
        }
    }
    // Same checked open as a reopen; caches attach before the index is shared.
    open_source_policy(&dir, source, false, false)
}

impl Database {
    /// Experimental: whether maintenance prepares derived caches for new runs.
    /// Enabled by default when the feature is compiled in.
    pub fn set_derived_indexes(&mut self, enabled: bool) {
        self.derived.disabled = !enabled;
    }

    pub(super) fn start_derived(&mut self) -> Result<bool> {
        if self.derived.disabled || self.derived.job.is_some() {
            return Ok(false);
        }
        let Some(run) = self
            .runs
            .iter()
            .find(|r| missing(r) && !self.derived.skipped.contains(&r.source.id))
        else {
            return Ok(false);
        };
        let (dir, source, index) = (self.dir.clone(), run.source.clone(), run.index.clone());
        let job_source = source.clone();
        let handle = std::thread::Builder::new()
            .name("siftwake-derived".into())
            .spawn(move || build(dir, source, index))?;
        self.derived.job = Some(Job {
            source: job_source,
            handle,
        });
        Ok(true)
    }

    /// Install a finished result. `wait` joins an unfinished worker.
    pub(super) fn collect_derived(&mut self, wait: bool) -> Result<bool> {
        if !wait
            && !self
                .derived
                .job
                .as_ref()
                .is_some_and(|j| j.handle.is_finished())
        {
            return Ok(false);
        }
        let Some(job) = self.derived.job.take() else {
            return Ok(false);
        };
        let result = job
            .handle
            .join()
            .map_err(|_| Error::Corrupt("derived cache worker panicked".into()))?;
        let Some(at) = self.runs.iter().position(|r| r.source == job.source) else {
            // Merged away meanwhile; reclaim removes the run's cache files.
            return Ok(true);
        };
        match result {
            Ok(run) if !missing(&run) => {
                self.runs[at] = run;
                self.refresh_snapshots()?;
            }
            // A derived cache never fails the database; the run keeps its
            // current handle and normal search paths.
            Ok(_) | Err(_) => {
                self.derived.skipped.insert(job.source.id);
            }
        }
        Ok(true)
    }

    /// Prepare every missing cache synchronously.
    pub(super) fn drain_derived(&mut self) -> Result<()> {
        loop {
            self.collect_derived(true)?;
            if !self.start_derived()? {
                return Ok(());
            }
        }
    }

    pub(super) fn finish_derived_on_close(&mut self) {
        if let Some(job) = self.derived.job.take() {
            let _ = job.handle.join();
        }
    }
}

#[cfg(all(test, feature = "experimental-mtime-order"))]
mod tests {
    use crate::{Database, Document, Guard, Key, Mutation, Query};
    use std::collections::BTreeMap;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn put(id: &str, text: &str, mtime: i64) -> Mutation {
        Mutation::Put {
            document: Document {
                key: Key::new("shared", "files", id),
                title: String::new(),
                text: text.into(),
                fields: BTreeMap::from([("mtime".into(), mtime.into())]),
                links: vec![],
            },
            guard: Guard::Any,
        }
    }
    fn ids(db: &Database, text: &str) -> Vec<String> {
        let mut q = Query::new("shared");
        q.collection = Some("files".into());
        q.text = text.into();
        q.limit = 10;
        db.search_recent(&q)
            .unwrap()
            .hits
            .into_iter()
            .map(|d| d.document.key.id)
            .collect()
    }
    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("siftwake-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn result_for_a_run_merged_away_meanwhile_is_dropped() {
        let dir = temp("derived-merged");
        let mut db = Database::open(&dir).unwrap();
        db.set_derived_indexes(false);
        db.commit(vec![put("a", "kendisine", 3), put("b", "kendisine", 7)])
            .unwrap();
        db.flush().unwrap();
        db.commit(vec![put("c", "kendisine", 5)]).unwrap();
        db.flush().unwrap();
        db.set_derived_indexes(true);
        assert!(db.start_derived().unwrap());
        let source = db.derived.job.as_ref().unwrap().source.clone();
        db.compact().unwrap();
        db.wait_for_compaction().unwrap();
        assert!(!db.runs.iter().any(|r| r.source == source));
        assert!(db.collect_derived(true).unwrap());
        assert!(db.derived.job.is_none());
        assert_eq!(ids(&db, "kendisine"), vec!["b", "c", "a"]);
        db.maintain_idle().unwrap();
        assert!(db.word_index_bytes() > 0);
        assert_eq!(ids(&db, "kendisine"), vec!["b", "c", "a"]);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[ignore = "subprocess helper, started by process_kill_during_derived_build"]
    fn derived_child() {
        let path = std::env::var_os("FDB_TEST_DERIVED_ROOT").unwrap();
        let mut db = Database::open(path).unwrap();
        db.maintain_idle().unwrap();
        unreachable!("the parent kills this process before installation");
    }

    #[test]
    fn process_kill_during_derived_build_keeps_results_and_reattaches() {
        let dir = temp("derived-kill");
        {
            let mut db = Database::open(&dir).unwrap();
            db.set_derived_indexes(false);
            db.commit(vec![put("a", "zafer ışık", 5), put("b", "zafer", 9)])
                .unwrap();
            db.flush().unwrap();
        }
        let marker = dir.join("stage.marker");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "engine::derived::tests::derived_child",
                "--ignored",
            ])
            .env("FDB_TEST_DERIVED_ROOT", &dir)
            .env("FDB_TEST_DERIVED_MARKER", &marker)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while !marker.exists() {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "child did not reach stage"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        child.kill().unwrap();
        child.wait().unwrap();
        std::fs::remove_file(&marker).unwrap();
        // Files were complete before the kill: the reopen attaches them.
        let db = Database::open(&dir).unwrap();
        assert!(db.word_index_bytes() > 0 && db.order_index_bytes() > 0);
        assert_eq!(ids(&db, "zafer"), vec!["b", "a"]);
        assert_eq!(ids(&db, "ışık"), vec!["a"]);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod bounded_builder_tests {
    use super::*;
    use crate::{Document, Guard, Key, Mutation};
    use std::collections::BTreeMap;

    fn put(id: &str, title: &str, text: &str) -> Mutation {
        Mutation::Put {
            document: Document {
                key: Key::new("shared", "files", id),
                title: title.into(),
                text: text.into(),
                fields: BTreeMap::new(),
                links: vec![],
            },
            guard: Guard::Any,
        }
    }

    #[test]
    fn bounded_builder_output_equals_in_memory_builder_byte_for_byte() {
        let dir = std::env::temp_dir().join(format!("siftwake-bounded-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut db = Database::open(&dir).unwrap();
        db.set_derived_indexes(false);
        let words = [
            "kendisine",
            "çıkacağını",
            "İstanbul",
            "IŞIK",
            "ışık,",
            "a-b",
            "x",
            "ve",
            "zafer.",
            "olduğu",
            "ÇALIŞMALARIYLA",
            "Iğdır",
            "\u{0130}nternet",
            "ß",
            "ﬁle",
        ];
        let mut state = 7u64;
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        for round in 0..3 {
            let mut batch = Vec::new();
            for n in 0..150 {
                let id = format!("{:04}", (n * 7 + round * 11) % 200);
                let count = next() % 30;
                let mut text: Vec<String> = (0..count)
                    .map(|_| words[next() % words.len()].to_owned())
                    .collect();
                if n % 17 == 0 {
                    text.push("y".repeat(70_000 + next() % 100));
                }
                if n % 23 == 0 {
                    text.clear();
                }
                let title = words[next() % words.len()];
                batch.push((id, title, text.join(if n % 3 == 0 { "\n" } else { " " })));
            }
            batch.sort();
            batch.dedup_by(|a, b| a.0 == b.0);
            let mut mutations: Vec<Mutation> = batch
                .iter()
                .map(|(id, title, text)| put(id, title, text))
                .collect();
            if round > 0 {
                mutations.push(Mutation::Delete {
                    key: Key::new("shared", "files", &format!("{:04}", round * 3)),
                    guard: Guard::Any,
                });
                mutations.sort_by_key(|m| match m {
                    Mutation::Put { document, .. } => document.key.id.clone(),
                    Mutation::Delete { key, .. } => key.id.clone(),
                });
                mutations.dedup_by(|a, b| {
                    let key = |m: &Mutation| match m {
                        Mutation::Put { document, .. } => document.key.id.clone(),
                        Mutation::Delete { key, .. } => key.id.clone(),
                    };
                    key(a) == key(b)
                });
            }
            db.commit(mutations).unwrap();
            db.flush().unwrap();
        }
        assert!(db.runs.len() >= 3);
        for run in &db.runs {
            if run.source.kind != Kind::Run {
                continue;
            }
            let binding = word_binding(&run.source, &run.index);
            let reference = dir.join("reference.words.idx");
            crate::segment::words::build_in_memory(&run.index, &reference, binding).unwrap();
            let expected = std::fs::read(&reference).unwrap();
            for budget in [64, 4096, crate::segment::words_build::SORT_BUDGET] {
                let target = dir.join(format!("bounded-{budget}.words.idx"));
                let stats =
                    crate::segment::words_build::build(&run.index, &target, binding, budget)
                        .unwrap();
                assert_eq!(std::fs::read(&target).unwrap(), expected, "budget {budget}");
                assert_eq!(stats.bytes, expected.len() as u64);
                std::fs::remove_file(&target).unwrap();
            }
            std::fs::remove_file(&reference).unwrap();
        }
        let leftovers: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.contains(".build-") || n.contains(".spill-"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
