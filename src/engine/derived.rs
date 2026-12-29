//! Experimental background generation of per-run derived caches (word
//! dictionary, mtime order) after flush and merge.
//!
//! A worker reads one immutable run through its shared index, writes the
//! missing cache files and opens a fresh handle for the same run with the
//! caches attached. The writer installs that handle only if the run is still
//! live; existing snapshots keep their old handle, so one query never sees
//! its candidate and verification choice change. Commits never wait.
use super::*;
use std::time::{Duration, Instant};

pub(super) struct Job {
    source: Source,
    handle: JoinHandle<Result<Run>>,
}

#[derive(Default)]
pub(super) struct State {
    /// Running workers, oldest first.
    pub(super) jobs: Vec<Job>,
    /// Runs whose caches could not be prepared; not retried in this handle.
    pub(super) skipped: std::collections::BTreeSet<u64>,
    /// Runs whose build met an I/O error (a full disk, say), with the time
    /// maintenance tries again.
    pub(super) retry: BTreeMap<u64, Instant>,
    pub(super) disabled: bool,
    /// Runs present at open whose caches maintenance still checks in the
    /// background, with the next position (`DiskIndex::scrub`). Runs this
    /// handle writes later have fresh caches.
    pub(super) scrub: std::collections::VecDeque<(u64, u64)>,
}

/// Wait after a cache build met an I/O error. The run's searches stay correct
/// without the cache; a loop of builds on a full disk would help nobody.
const RETRY: Duration = Duration::from_secs(30);

/// Cache blocks (64 KiB) checked per maintenance step.
pub(super) const SCRUB_BLOCKS: u64 = 64;

/// Upper bound for parallel builds in maintain_idle.
const DRAIN_WORKERS: usize = 4;

/// Caches a build should leave behind besides the word dictionary.
#[derive(Clone, Default)]
struct Wanted {
    /// The mtime order: `mtime` is in `Options::sorted_fields`.
    order: bool,
    /// The other fields of `Options::sorted_fields`.
    fields: Vec<String>,
}

fn build(
    dir: PathBuf,
    source: Source,
    index: Arc<DiskIndex>,
    budget: usize,
    wanted: Wanted,
) -> Result<Run> {
    let binding = word_binding(&source, &index);
    let words = source.path(&dir, crate::segment::words::SUFFIX);
    let damaged = index.damaged();
    // A dictionary or gram file found damaged in use is built again from the
    // documents, as if it were missing.
    let mut need_words = damaged & crate::segment::DAMAGED_WORDS != 0
        || (index.word_bytes().is_none()
            && crate::segment::words::WordIndex::load(&words, binding).is_err());
    let grams = source.path(&dir, crate::segment::words::GRAMS_SUFFIX);
    // A dictionary written without gram lists (commits, merges) gets them in
    // a gram file, from its word records.
    if !need_words
        && let Some(w) = index.word_index()
        && !w.has_grams()
        && crate::segment::words::GramFile::load(&grams, w).is_err()
    {
        // A stale or partial file from an earlier build is not in use.
        let _ = std::fs::remove_file(&grams);
        match crate::segment::words_build::build_grams(w, &grams, budget) {
            Ok(_) => {}
            // The records it reads are damaged: rebuild the dictionary.
            Err(Error::Corrupt(_)) => need_words = true,
            Err(e) => return Err(e),
        }
    }
    if need_words {
        // The new dictionary has its gram lists inline.
        let _ = std::fs::remove_file(&grams);
    }
    let order = source.path(&dir, crate::segment::order::SUFFIX);
    // A damaged file is replaced even when no field asks for it any more.
    let mut need_order = damaged & crate::segment::DAMAGED_ORDER != 0
        || (wanted.order
            && ((index.order_bytes().is_none() || index.order_memory_columns().is_some())
                && crate::segment::order::OrderIndex::load(&order, binding).is_err()));
    // Columns its writer built: the file is written from them, no document read.
    if need_order && let Some(c) = index.order_memory_columns() {
        let live = c.order.clone();
        crate::segment::order::write(&order, binding, c.values.clone(), live)?;
        need_order = false;
    }
    // Field caches missing on disk, with their paths.
    let fields: Vec<(String, PathBuf)> = wanted
        .fields
        .iter()
        .map(|f| {
            let path = source.path(&dir, &crate::segment::order::field_suffix(f));
            (f.clone(), path)
        })
        .filter(|(f, path)| {
            // Fully checked, as queries use it: a damaged cache is rebuilt.
            crate::segment::order::OrderIndex::load_field(path, binding, f)
                .and_then(|o| o.check())
                .is_err()
        })
        .collect();
    if need_words {
        // One read of every document feeds every cache.
        let collect = need_order || !fields.is_empty();
        let slots = if collect { index.len() } else { 0 };
        let mut mtime = vec![i64::MIN; if need_order { slots } else { 0 }];
        let mut values = vec![vec![i64::MIN; slots]; fields.len()];
        let mut live = Vec::new();
        crate::segment::words_build::build(&index, &words, binding, budget, |id, stored| {
            if collect {
                {
                    if need_order {
                        mtime[id as usize] =
                            crate::segment::order::document_mtime(&stored.document.fields);
                    }
                    for (n, (field, _)) in fields.iter().enumerate() {
                        values[n][id as usize] =
                            crate::segment::order::field_value(&stored.document.fields, field);
                    }
                }
                live.push(id);
            }
            let _ = stored;
        })?;
        {
            if need_order {
                crate::segment::order::write(&order, binding, mtime, live.clone())?;
            }
            for ((field, path), values) in fields.iter().zip(values) {
                crate::segment::order::write_field(path, binding, field, values, live.clone())?;
            }
        }
    } else {
        {
            if need_order {
                index.build_order(&order, binding)?;
            }
            if !fields.is_empty() {
                crate::segment::order::build_fields(&index, binding, &fields)?;
            }
        }
    }
    #[cfg(test)]
    if let Some(marker) = std::env::var_os("FDB_TEST_DERIVED_MARKER") {
        std::fs::write(marker, "built")?;
        loop {
            std::thread::park();
        }
    }
    // Same open as a reopen; caches attach before the index is shared. With
    // a seal (maintain_idle writes them first) this skips the strict pass.
    let mut run = open_source_sealed(&dir, source)?;
    Arc::get_mut(&mut run.index)
        .ok_or_else(|| Error::Invalid("derived run already shared".into()))?
        .keep_write_guards(&index)?;
    Ok(run)
}

impl State {
    /// Runs whose caches a worker is building.
    pub(super) fn building(&self) -> std::collections::BTreeSet<u64> {
        self.jobs.iter().map(|job| job.source.id).collect()
    }
    /// No build for this run now: it failed for good, or its retry is due later.
    fn waits(&self, id: u64) -> bool {
        self.skipped.contains(&id) || self.retry.get(&id).is_some_and(|at| *at > Instant::now())
    }
    #[cfg(test)]
    pub(super) fn retry_now(&mut self) -> usize {
        std::mem::take(&mut self.retry).len()
    }
}

impl Database {
    /// Whether maintenance prepares derived caches for new runs.
    /// Enabled by default when the feature is compiled in.
    pub(crate) fn set_derived_indexes(&mut self, enabled: bool) {
        self.derived.disabled = !enabled;
    }

    /// Order caches of the fields in `Options::sorted_fields`.
    fn wanted(&self) -> Wanted {
        {
            Wanted {
                order: self.sorted_fields.iter().any(|f| f == "mtime"),
                fields: self
                    .sorted_fields
                    .iter()
                    .filter(|f| *f != "mtime")
                    .cloned()
                    .collect(),
            }
        }
    }

    /// The run lacks a derived cache that `wanted` asks for.
    fn missing(&self, run: &Run, wanted: &Wanted) -> bool {
        if run.source.kind != Kind::Run {
            return false;
        }
        // Its caches may all be there; the job still writes the open seal.
        if run.index.needs_seal() || run.index.damaged() != 0 {
            return true;
        }
        {
            if wanted.order && run.index.order_bytes().is_none() {
                return true;
            }
            if wanted
                .fields
                .iter()
                .any(|f| self.sorted_cache(run, f).is_none())
            {
                return true;
            }
        }
        let _ = wanted;
        run.index.word_index().is_none_or(|w| !w.has_grams())
    }

    /// A worker is running, or a live run still lacks a cache that maintenance
    /// would build. Host tick loops keep polling until this is false.
    pub(super) fn derived_pending(&self) -> bool {
        if !self.derived.jobs.is_empty() {
            return true;
        }
        if self.derived.disabled {
            return false;
        }
        let wanted = self.wanted();
        self.runs
            .iter()
            .any(|r| self.missing(r, &wanted) && !self.derived.waits(r.source.id))
    }

    /// Live runs with a derived cache found damaged: their searches stay
    /// correct but scan documents until maintenance rebuilds the cache.
    pub fn damaged_index_runs(&self) -> usize {
        self.runs.iter().filter(|r| r.index.damaged() != 0).count()
    }

    /// Background cache checks remain (`scrub_step`).
    pub(super) fn scrub_pending(&self) -> bool {
        !self.derived.disabled && !self.derived.scrub.is_empty()
    }

    /// Queue every run of a fresh open for the background check.
    pub(super) fn queue_scrub(&mut self) {
        self.derived.scrub = (self.runs.iter())
            .filter(|r| r.source.kind == Kind::Run)
            .map(|r| (r.source.id, 0))
            .collect();
    }

    /// One bounded step of the background cache check; false when none is
    /// left.
    pub(super) fn scrub_step(&mut self) -> bool {
        if !self.scrub_pending() {
            return false;
        }
        let queue = &mut self.derived.scrub;
        let Some((id, at)) = queue.pop_front() else {
            return false;
        };
        // A run merged away meanwhile needs no check.
        if let Some(run) = self.runs.iter().find(|r| r.source.id == id)
            && let Some(next) = run.index.scrub(at, SCRUB_BLOCKS)
        {
            queue.push_front((id, next));
        }
        true
    }

    /// Start workers for runs without caches, up to limit at once. The sort
    /// budget is shared, so parallel builds keep the same memory ceiling.
    pub(super) fn start_derived_limit(&mut self, limit: usize) -> Result<bool> {
        let mut started = false;
        let wanted = self.wanted();
        // A running merge or revision replaces its inputs; caches built for
        // them would not be installed.
        let replaced = |r: &Run| {
            (self.job.iter().chain(&self.small_job)).any(|j| j.inputs.contains(&r.source))
                || self.background_revision.base().contains(&r.source)
        };
        while !self.derived.disabled && self.derived.jobs.len() < limit {
            let ready = |r: &&Run| {
                self.missing(r, &wanted)
                    && !replaced(r)
                    && !self.derived.waits(r.source.id)
                    && !self.derived.jobs.iter().any(|j| j.source == r.source)
            };
            // Damaged caches first: every search of their run scans.
            let Some(run) = (self.runs.iter())
                .filter(ready)
                .find(|r| r.index.damaged() != 0)
                .or_else(|| self.runs.iter().find(ready))
            else {
                break;
            };
            let (dir, source, index) = (self.dir.clone(), run.source.clone(), run.index.clone());
            let job_source = source.clone();
            let budget = (crate::segment::words_build::SORT_BUDGET / limit).max(64 * 1024);
            let job_wanted = wanted.clone();
            let handle = std::thread::Builder::new()
                .name("siftwake-derived".into())
                .spawn(move || build(dir, source, index, budget, job_wanted))?;
            self.derived.jobs.push(Job {
                source: job_source,
                handle,
            });
            started = true;
        }
        Ok(started)
    }

    /// Background maintenance: one worker, so commits keep their CPU.
    pub(super) fn start_derived(&mut self) -> Result<bool> {
        self.start_derived_limit(1)
    }

    /// Install finished results. With wait, join the oldest unfinished worker.
    pub(super) fn collect_derived(&mut self, wait: bool) -> Result<bool> {
        let at = if wait {
            if self.derived.jobs.is_empty() {
                return Ok(false);
            }
            0
        } else {
            match self
                .derived
                .jobs
                .iter()
                .position(|j| j.handle.is_finished())
            {
                Some(at) => at,
                None => return Ok(false),
            }
        };
        let job = self.derived.jobs.remove(at);
        let result = job
            .handle
            .join()
            .map_err(|_| Error::Corrupt("derived cache worker panicked".into()))?;
        let Some(at) = self.runs.iter().position(|r| r.source == job.source) else {
            // Merged away meanwhile; reclaim removes the run's cache files.
            return Ok(true);
        };
        match result {
            Ok(run) if !self.missing(&run, &self.wanted()) => {
                self.runs[at] = run;
                self.refresh_snapshots()?;
            }
            // A derived cache never fails the database; the run keeps its
            // current handle and normal search paths.
            Err(Error::Io(_)) => {
                let at = Instant::now() + RETRY;
                self.derived.retry.insert(job.source.id, at);
            }
            Ok(_) | Err(_) => {
                self.derived.skipped.insert(job.source.id);
            }
        }
        Ok(true)
    }

    /// Experimental: wait until every live run has its derived caches,
    /// building missing ones in parallel. `maintain_idle` only starts them.
    pub fn wait_for_derived_indexes(&mut self) -> Result<()> {
        self.healthy()?;
        self.drain_derived()
    }

    fn drain_workers() -> usize {
        std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, DRAIN_WORKERS))
    }

    /// Start missing caches on several workers and return; results install
    /// on later commits, polls or `wait_for_derived_indexes`.
    pub(super) fn start_derived_background(&mut self) -> Result<bool> {
        self.derived.retry.clear();
        self.start_derived_limit(Self::drain_workers())
    }

    /// Install every finished result without waiting.
    pub(super) fn collect_finished_derived(&mut self) -> Result<()> {
        while self.collect_derived(false)? {}
        Ok(())
    }

    /// Prepare every missing cache synchronously, several runs in parallel.
    pub(super) fn drain_derived(&mut self) -> Result<()> {
        let workers = Self::drain_workers();
        // Asked for explicitly: one try now, whatever failed before.
        self.derived.retry.clear();
        loop {
            self.start_derived_limit(workers)?;
            if !self.collect_derived(true)? {
                return Ok(());
            }
        }
    }

    pub(super) fn finish_derived_on_close(&mut self) {
        for job in self.derived.jobs.drain(..) {
            let _ = job.handle.join();
        }
    }
}

#[cfg(test)]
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
        db.search(&crate::model::sorted_by(
            &q,
            "mtime",
            crate::SortOrder::Desc,
        ))
        .unwrap()
        .hits
        .into_iter()
        .map(|d| d.key.id)
        .collect()
    }
    /// `maintain_idle` again while the caches it started are being built: it
    /// removes what a crash left, not the files of the build.
    #[test]
    fn maintenance_leaves_the_files_of_a_running_build() {
        let dir = temp("running-build");
        let mut db = Database::open(&dir).unwrap();
        db.commit([put("a", "bir belge", 1)]).unwrap();
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        let source = db.runs[0].source.clone();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        db.derived.jobs.push(super::Job {
            source: source.clone(),
            handle: std::thread::spawn(move || {
                let _ = wait.recv();
                Err(crate::Error::Invalid("test".into()))
            }),
        });
        let name = |id: u64, end: &str| dir.join(format!("run-{id:016x}.build-7-1-0{end}"));
        let of_build = [name(source.id, ""), name(source.id, ".spill-3")];
        let left = [name(source.id + 1000, ""), dir.join("input-7-1.tmp")];
        for path in of_build.iter().chain(&left) {
            std::fs::write(path, b"x").unwrap();
        }
        db.maintain_idle().unwrap();
        assert!(of_build.iter().all(|path| path.exists()));
        assert!(!left.iter().any(|path| path.exists()));
        drop(go);
        db.wait_for_derived_indexes().unwrap();
        db.maintain_idle().unwrap();
        assert!(!of_build.iter().any(|path| path.exists()));
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }
    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("siftwake-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The rarest gram of a term is in 71 words, the others in 5,000, and the
    /// term in one word. Stopping at the 71 took it for a broad term, whose
    /// first page checks documents: hundreds of ms for a rare word.
    #[test]
    fn a_rare_substring_of_common_grams_is_answered_from_the_dictionary() {
        let dir = temp("rare-substring");
        let mut db = Database::open(&dir).unwrap();
        let mut text = String::from("aqwerxa");
        for n in 0..5_000 {
            text += &format!(" {n}wer {n}erx");
        }
        for n in 0..70 {
            text += &format!(" qwe{n}");
        }
        db.commit(vec![put("a", &text, 1), put("b", "qwe wer erx", 2)])
            .unwrap();
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        assert_eq!(db.runs.len(), 1);
        let words = db.runs[0].index.word_index().unwrap();
        let plan = (words.plan_for("qwerx", crate::Match::Substring).unwrap()).unwrap();
        assert_eq!(plan.tokens.len(), 1);
        assert!(plan.fits_first_page());
        let mut q = Query::new("shared");
        q.text = "qwerx".into();
        q.matching = crate::Match::Substring;
        let hits = db.search(&q).unwrap().hits;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].key.id, "a");
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A word in many documents, in date order: the page is found near the
    /// start of the order, or, when the matches are far down, from their list.
    /// Both give what sorting every match gives.
    #[test]
    fn a_frequent_word_in_date_order_walks_the_order() {
        let dir = temp("dense-order");
        let mut db = Database::open_with_options(
            &dir,
            crate::Options {
                sorted_fields: vec!["mtime".into()],
                ..Default::default()
            },
        )
        .unwrap();
        // Dates repeat; "eski" is only in old documents, "yeni" only in new.
        let mtime = |n: i64| (n * 7919) % 1000;
        let text = |n: i64, version: i64| {
            let age = if mtime(n) < 300 { "eski" } else { "yeni" };
            let even = if (n + version) % 2 == 0 {
                "cift"
            } else {
                "tek"
            };
            format!("hepsi {age} {even}")
        };
        db.commit((0..6000).map(|n| put(&format!("d{n:05}"), &text(n, 0), mtime(n))))
            .unwrap();
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        // Hides every seventh slot of the first run.
        let updated = (0..6000).step_by(7);
        db.commit(updated.map(|n| put(&format!("d{n:05}"), &text(n, 1), mtime(n))))
            .unwrap();
        let now = |n: i64| text(n, i64::from(n % 7 == 0));
        for mode in [
            crate::Match::Word,
            crate::Match::Prefix,
            crate::Match::Substring,
        ] {
            for term in [
                "hepsi",
                "eski",
                "yeni",
                "cift",
                "tek",
                "eski cift",
                "yeni tek",
            ] {
                for order in [crate::SortOrder::Desc, crate::SortOrder::Asc] {
                    for limit in [1, 50, 200] {
                        let mut q = Query::new("shared");
                        q.text = term.into();
                        q.matching = mode;
                        q.limit = limit;
                        let q = crate::model::sorted_by(&q, "mtime", order);
                        let mut want: Vec<(i64, i64)> = (0..6000)
                            .filter(|&n| term.split(' ').all(|t| now(n).contains(t)))
                            .map(|n| match order {
                                crate::SortOrder::Desc => (-mtime(n), n),
                                crate::SortOrder::Asc => (mtime(n), n),
                            })
                            .collect();
                        want.sort_unstable();
                        let want: Vec<String> = (want.iter().take(limit))
                            .map(|(_, n)| format!("d{n:05}"))
                            .collect();
                        let hits = db.search(&q).unwrap().hits;
                        let got: Vec<String> = hits.into_iter().map(|h| h.key.id).collect();
                        assert_eq!(got, want, "{term} {mode:?} {order:?} {limit}");
                    }
                }
            }
        }
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// A substring search reads documents only until it knows better: a rare
    /// one goes on from the dictionary, with and without gram lists, in key
    /// and in mtime order. Every page is the one a scan of the texts gives.
    #[test]
    fn a_rare_substring_leaves_the_documents_for_the_dictionary() {
        let dir = temp("late-dictionary");
        let mut db = Database::open_with_options(
            &dir,
            crate::Options {
                sorted_fields: vec!["mtime".into()],
                ..Default::default()
            },
        )
        .unwrap();
        db.set_derived_indexes(false);
        // Updated once, in two commits: hidden slots and several runs.
        let text = |n: i64| format!("ortak{} kimlik{n:05}x sayı{}q7", n % 300, n % 9);
        let mtime = |n: i64| (n * 7919) % 1000;
        for part in 0..3 {
            let ids = (0..6000).filter(|n| n % 3 == part);
            db.commit(ids.map(|n| put(&format!("d{n:05}"), &text(n), mtime(n))))
                .unwrap();
        }
        db.commit((0..6000).step_by(5).map(|n| {
            let n = n + 100_000;
            put(&format!("d{:05}", n - 100_000), &text(n), mtime(n))
        }))
        .unwrap();
        let now = |n: i64| if n % 5 == 0 { n + 100_000 } else { n };
        for built in [false, true] {
            if built {
                db.set_derived_indexes(true);
                db.maintain_idle().unwrap();
                db.wait_for_derived_indexes().unwrap();
            }
            for term in [
                "imlik001",
                "imlik00",
                "imlik1000",
                "599",
                "k05",
                "zz",
                "9x",
                "8q",
                "q7",
                "rtak1",
                "rtak",
                "a",
                "yok",
                "ı3",
                "5999 q7",
                "9x 8q",
            ] {
                for sort in [
                    None,
                    Some(crate::SortOrder::Desc),
                    Some(crate::SortOrder::Asc),
                ] {
                    for limit in [1, 50, 200] {
                        let mut q = Query::new("shared");
                        q.text = term.into();
                        q.matching = crate::Match::Substring;
                        q.limit = limit;
                        let mut want: Vec<(i64, i64)> = (0..6000)
                            .filter(|n| {
                                term.split(' ').all(|t| {
                                    crate::index::fold(&text(now(*n)))
                                        .contains(&crate::index::fold(t))
                                })
                            })
                            .map(|n| {
                                let m = mtime(now(n));
                                match sort {
                                    None => (0, n),
                                    Some(crate::SortOrder::Desc) => (-m, n),
                                    Some(crate::SortOrder::Asc) => (m, n),
                                }
                            })
                            .collect();
                        want.sort_unstable();
                        let want: Vec<String> = (want.iter().take(limit))
                            .map(|(_, n)| format!("d{n:05}"))
                            .collect();
                        if let Some(order) = sort {
                            q = crate::model::sorted_by(&q, "mtime", order);
                        }
                        let hits = db.search(&q).unwrap().hits;
                        let got: Vec<String> = hits.into_iter().map(|h| h.key.id).collect();
                        assert_eq!(got, want, "{term} {sort:?} {limit} {built}");
                    }
                }
            }
        }
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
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
        let source = db.derived.jobs[0].source.clone();
        db.compact().unwrap();
        db.wait_for_compaction().unwrap();
        assert!(!db.runs.iter().any(|r| r.source == source));
        assert!(db.collect_derived(true).unwrap());
        assert!(db.derived.jobs.is_empty());
        assert_eq!(ids(&db, "kendisine"), vec!["b", "c", "a"]);
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        assert!(db.word_index_bytes() > 0);
        assert_eq!(ids(&db, "kendisine"), vec!["b", "c", "a"]);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A host tick loop that stops at Idle must leave every run with its
    /// caches; Idle used to come while the derived worker was still running.
    #[test]
    fn poll_maintenance_is_idle_only_after_derived_caches() {
        use crate::MaintenanceStep;
        use crate::manifest::Kind;
        let dir = temp("derived-poll");
        let mut db = Database::open(&dir).unwrap();
        db.commit(vec![put("a", "kendisine", 3), put("b", "kendisine", 7)])
            .unwrap();
        db.flush().unwrap();
        db.commit(vec![put("c", "kendisine", 5)]).unwrap();
        db.flush().unwrap();
        // Bounded by time, not steps: under parallel test load the worker
        // can outlast many quick polls.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while db
            .poll_maintenance(std::time::Duration::from_millis(50))
            .unwrap()
            != MaintenanceStep::Idle
        {
            assert!(
                std::time::Instant::now() < deadline,
                "maintenance never became idle"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(!db.derived_pending());
        let runs: Vec<_> = db
            .runs
            .iter()
            .filter(|r| r.source.kind == Kind::Run)
            .collect();
        assert!(!runs.is_empty());
        for run in runs {
            assert!(run.index.order_bytes().is_some(), "order cache missing");
            assert!(run.index.word_index().is_some_and(|w| w.has_grams()));
            // A merge output that has every cache from the merge is still
            // sealed, so the next process open is not a strict pass.
            assert!(
                run.source.path(&dir, crate::segment::seal::SUFFIX).exists(),
                "run {} has no open seal",
                run.source.id
            );
        }
        assert_eq!(ids(&db, "kendisine"), vec!["b", "c", "a"]);
        drop(db);
        let db = Database::open(&dir).unwrap();
        assert!(!db.derived_pending());
        assert_eq!(ids(&db, "kendisine"), vec!["b", "c", "a"]);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Under a steady write load a merge is nearly always running. A tick
    /// must still build caches for the runs that merge does not read, and
    /// leave its inputs alone: their caches would never be installed.
    #[test]
    fn tick_builds_caches_beside_a_running_merge() {
        use crate::manifest::Kind;
        let dir = temp("derived-beside");
        let mut db = Database::open(&dir).unwrap();
        db.set_derived_indexes(false);
        db.commit(vec![put("a", "kendisine", 3)]).unwrap();
        db.flush().unwrap();
        db.commit(vec![put("b", "kendisine", 7)]).unwrap();
        db.flush().unwrap();
        let pause = super::super::test_jobs::pause(&dir);
        assert!(db.start_compaction().unwrap());
        pause.wait_entered();
        let inputs = db.job.as_ref().unwrap().inputs.clone();
        db.commit(vec![put("c", "kendisine", 5)]).unwrap();
        db.flush().unwrap();
        let fresh = db
            .runs
            .iter()
            .find(|r| r.source.kind == Kind::Run && !inputs.contains(&r.source))
            .unwrap()
            .source
            .clone();
        db.set_derived_indexes(true);
        // The merge is still paused: the old tick returned here without work.
        assert!(db.maintenance_tick().unwrap());
        assert!(db.job.is_some());
        assert_eq!(db.derived.jobs.len(), 1);
        assert_eq!(db.derived.jobs[0].source, fresh);
        assert!(db.collect_derived(true).unwrap());
        let run = db.runs.iter().find(|r| r.source == fresh).unwrap();
        assert!(run.index.word_index().is_some_and(|w| w.has_grams()));
        assert!(run.index.order_bytes().is_some(), "order cache missing");
        // Nothing else to build while the merge holds the other runs.
        assert!(!db.maintenance_tick().unwrap());
        assert!(db.derived.jobs.is_empty());
        assert_eq!(ids(&db, "kendisine"), vec!["b", "c", "a"]);
        drop(pause);
        db.wait_for_compaction().unwrap();
        assert_eq!(ids(&db, "kendisine"), vec!["b", "c", "a"]);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Both caches are built only when the open asks for the order.
    fn open_ordered(path: impl AsRef<std::path::Path>) -> Database {
        Database::open(path).unwrap()
    }

    #[test]
    #[ignore = "subprocess helper, started by process_kill_during_derived_build"]
    fn derived_child() {
        let path = std::env::var_os("FDB_TEST_DERIVED_ROOT").unwrap();
        let mut db = open_ordered(path);
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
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
        let db = open_ordered(&dir);
        assert!(db.word_index_bytes() > 0 && db.order_index_bytes() > 0);
        assert_eq!(ids(&db, "zafer"), vec!["b", "a"]);
        assert_eq!(ids(&db, "ışık"), vec!["a"]);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn plain(id: &str, text: &str) -> Mutation {
        let mut m = put(id, text, 0);
        if let Mutation::Put { document, .. } = &mut m {
            document.fields.clear();
        }
        m
    }
    fn delete(id: &str) -> Mutation {
        Mutation::Delete {
            key: Key::new("shared", "files", id),
            guard: Guard::Any,
        }
    }
    fn order_files(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .filter(|e| {
                let name = e.as_ref().unwrap().file_name();
                name.to_string_lossy()
                    .ends_with(crate::segment::order::SUFFIX)
            })
            .count()
    }

    /// Each way a writer makes a run (streamed commit run, explicit flush of
    /// the shadow, background light flush) gives it mtime columns from the
    /// documents it holds; nothing is written until maintenance or a merge.
    #[test]
    fn writer_runs_carry_mtime_columns_and_maintenance_writes_them() {
        use crate::manifest::Kind;
        let dir = temp("writer-order");
        let mut db = Database::open(&dir).unwrap();
        // A large commit: its own run, straight from the stage.
        let mut big: Vec<_> = (0..300)
            .map(|n| put(&format!("s{n:03}"), "kelime", n))
            .collect();
        big.push(plain("s300", "kelime"));
        db.commit(big).unwrap();
        // Small commits go to the shadow; flush writes them as a run.
        db.commit(vec![put("x", "kelime", 1000), put("y", "kelime", -5)])
            .unwrap();
        db.commit(vec![delete("s299"), put("s010", "kelime", 2000)])
            .unwrap();
        db.flush().unwrap();
        db.commit(vec![put("z", "kelime", 1500), delete("x")])
            .unwrap();
        db.flush().unwrap();
        let runs: Vec<_> = db
            .runs
            .iter()
            .filter(|r| r.source.kind == Kind::Run)
            .collect();
        assert!(runs.len() >= 2, "{} runs", runs.len());
        for run in &runs {
            assert!(
                run.index.order_memory_columns().is_some(),
                "run {} has no writer columns",
                run.source.id
            );
        }
        assert_eq!(order_files(&dir), 0, "nothing written by the writer");
        let want = ["s010", "z", "s298", "s297", "s296"];
        assert_eq!(ids(&db, "kelime")[..5], want);
        let mut q = Query::new("shared");
        q.collection = Some("files".into());
        q.text = "kelime".into();
        q.limit = 3;
        let asc = db
            .search(&crate::model::sorted_by(&q, "mtime", crate::SortOrder::Asc))
            .unwrap();
        let asc: Vec<_> = asc.hits.into_iter().map(|d| d.key.id).collect();
        assert_eq!(asc, ["y", "s000", "s001"]);
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        assert!(order_files(&dir) > 0);
        assert_eq!(ids(&db, "kelime")[..5], want);
        drop(db);
        let db = Database::open(&dir).unwrap();
        assert!(!db.derived_pending());
        assert_eq!(ids(&db, "kelime")[..5], want);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A merge of runs with columns writes the output's order file from
    /// them; a merge with an input without columns leaves it to maintenance.
    #[test]
    fn merge_writes_output_order_from_input_columns() {
        use crate::manifest::Kind;
        let dir = temp("merge-order");
        let mut db = Database::open(&dir).unwrap();
        db.commit(vec![put("a", "kendisine", 3), put("d", "kendisine", 1)])
            .unwrap();
        db.flush().unwrap();
        db.commit(vec![put("b", "kendisine", 7), delete("d")])
            .unwrap();
        db.flush().unwrap();
        db.commit(vec![put("a", "kendisine", 9), plain("c", "kendisine")])
            .unwrap();
        db.flush().unwrap();
        assert_eq!(order_files(&dir), 0);
        assert!(db.start_compaction().unwrap());
        db.wait_for_compaction().unwrap();
        let merged: Vec<_> = db
            .runs
            .iter()
            .filter(|r| r.source.kind == Kind::Run)
            .collect();
        assert_eq!(merged.len(), 1);
        assert!(merged[0].index.order_bytes().is_some_and(|b| b > 0));
        assert!(merged[0].index.order_memory_columns().is_none());
        assert_eq!(order_files(&dir), 1);
        assert_eq!(ids(&db, "kendisine"), vec!["a", "b", "c"]);
        drop(db);
        // An order file of a run the manifest never published (a merge
        // killed after writing it) is removed.
        let order = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().ends_with(crate::segment::order::SUFFIX))
            .unwrap();
        let good = std::fs::read(&order).unwrap();
        // An ID below the next allocation whose run is gone.
        let orphan = dir.join(format!("run-{:016x}.{}", 2, crate::segment::order::SUFFIX));
        assert!(!dir.join(format!("run-{:016x}.swdb", 2)).exists());
        std::fs::write(&orphan, &good).unwrap();
        let mut db = Database::open(&dir).unwrap();
        assert_eq!(ids(&db, "kendisine"), vec!["a", "b", "c"]);
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        assert!(!orphan.exists(), "unpublished order file removed");
        assert_eq!(ids(&db, "kendisine"), vec!["a", "b", "c"]);
        drop(db);
        let mut db = Database::open(&dir).unwrap();
        assert_eq!(ids(&db, "kendisine"), vec!["a", "b", "c"]);
        // Reopened runs have no writer columns: the merge leaves the order
        // to maintenance, which reads the documents as before.
        db.commit(vec![put("e", "kendisine", 5)]).unwrap();
        db.flush().unwrap();
        drop(db);
        let mut db = Database::open(&dir).unwrap();
        db.set_derived_indexes(false);
        db.commit(vec![put("f", "kendisine", 8)]).unwrap();
        db.flush().unwrap();
        db.set_derived_indexes(true);
        assert!(db.start_compaction().unwrap());
        db.wait_for_compaction().unwrap();
        assert_eq!(ids(&db, "kendisine"), vec!["a", "f", "b", "e", "c"]);
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        assert!(!db.derived_pending());
        assert_eq!(ids(&db, "kendisine"), vec!["a", "f", "b", "e", "c"]);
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

    /// Every word and prefix plan, two-character terms included, gives the
    /// same slots as a scan of the run's documents.
    #[test]
    fn word_and_prefix_plans_match_a_scan_of_the_run() {
        let dir = std::env::temp_dir().join(format!("siftwake-plans-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut db = Database::open(&dir).unwrap();
        db.set_derived_indexes(false);
        let words = [
            "ve",
            "veri",
            "(ve",
            "x-ve",
            "“ve”",
            "deve",
            "ve,",
            "if",
            "ifade",
            "tarif",
            "(if",
            "Ankara'nın",
            "kartal",
            "(kartal)",
            "kar'tal",
            "2024",
            "rapor2024",
            "a1b",
            "id",
            "idare",
            "fikir",
            "[id]",
            "İstanbul",
            "Iğdır",
            "ışık",
            "x",
            "ö",
        ];
        let mut state = 11u64;
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        for round in 0..2 {
            let mut batch = Vec::new();
            for n in 0..120 {
                let id = format!("{:04}", (n * 7 + round * 5) % 150);
                let text: Vec<&str> = (0..next() % 9)
                    .map(|_| words[next() % words.len()])
                    .collect();
                let title = if n % 5 == 0 {
                    words[next() % words.len()]
                } else {
                    ""
                };
                batch.push((id, title, text.join(if n % 2 == 0 { " " } else { "\n" })));
            }
            batch.sort();
            batch.dedup_by(|a, b| a.0 == b.0);
            db.commit(batch.iter().map(|(i, t, x)| put(i, t, x)))
                .unwrap();
            db.flush().unwrap();
        }
        let terms = [
            "ve", "if", "id", "ka", "ar", "20", "ri", "ka'", "kartal", "ankara", "ifa", "ver",
            "zz", "a1", "x", "ist", "igdir", "isik", "o",
        ];
        for run in &db.runs {
            if run.source.kind != Kind::Run {
                continue;
            }
            let binding = word_binding(&run.source, &run.index);
            let path = dir.join("check.words.idx");
            crate::segment::words::build_in_memory(&run.index, &path, binding).unwrap();
            let w = crate::segment::words::WordIndex::load(&path, binding).unwrap();
            for mode in [
                crate::Match::Word,
                crate::Match::Prefix,
                crate::Match::Substring,
            ] {
                for term in terms {
                    let mut want = Vec::new();
                    for id in 0..run.index.len() as u32 {
                        if run.index.deleted(id) {
                            continue;
                        }
                        let d = run.index.read_document(id).unwrap().document;
                        if [&d.title, &d.text]
                            .iter()
                            .any(|f| crate::index::term_in(&crate::index::fold(f), term, mode))
                        {
                            want.push(id);
                        }
                    }
                    let plan = w.plan_for(term, mode).unwrap();
                    let two = term.chars().count() == 2;
                    if mode != crate::Match::Substring && two {
                        let plan = plan.as_ref().expect("two-character terms are planned");
                        assert!(plan.fits_first_page(), "{mode:?} {term}");
                    }
                    if let Some(plan) = plan {
                        let got = w.term_slots(term, &plan, None, mode).unwrap();
                        assert_eq!(got, want, "{mode:?} {term:?}");
                    }
                }
            }
            drop(w);
            std::fs::remove_file(&path).unwrap();
        }
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A dictionary with thousands of tokens: prefix ranges found with
    /// windows equal plain bisection, and scattered candidate tokens read in
    /// shared windows give the slots of a document scan.
    #[test]
    fn windowed_dictionary_reads_match_bisection_and_a_scan() {
        let dir = std::env::temp_dir().join(format!("siftwake-windows-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut db = Database::open(&dir).unwrap();
        db.set_derived_indexes(false);
        let mut batch = Vec::new();
        for n in 0..3000u32 {
            // Plain tokens, tokens with an inner word start, and one long
            // posting list so some records are large.
            let mut text = format!(
                "w{n:04}a (w{:04}b x-w{:03} kara{}",
                n * 7 % 3000,
                n % 900,
                n % 50
            );
            if n % 3 == 0 {
                text.push_str(" ortak");
            }
            batch.push(put(&format!("{n:05}"), "", &text));
        }
        db.commit(batch).unwrap();
        db.flush().unwrap();
        let terms = [
            "w", "w0", "w00", "w012", "w0123", "w1999a", "w2999", "w3", "wz", "kara", "kara4",
            "ortak", "ort", "a", "zz", "x", "(w", "w05", "w2",
        ];
        let mut checked = 0;
        for run in &db.runs {
            if run.source.kind != Kind::Run {
                continue;
            }
            let binding = word_binding(&run.source, &run.index);
            let path = dir.join("check.words.idx");
            crate::segment::words::build_in_memory(&run.index, &path, binding).unwrap();
            let w = crate::segment::words::WordIndex::load(&path, binding).unwrap();
            for term in terms {
                assert_eq!(
                    w.prefix_range(term).unwrap(),
                    w.prefix_range_bisect(term).unwrap(),
                    "{term:?}"
                );
            }
            for mode in [crate::Match::Word, crate::Match::Prefix] {
                for term in terms {
                    let Some(plan) = w.plan_for(term, mode).unwrap() else {
                        continue;
                    };
                    let mut want = Vec::new();
                    for id in 0..run.index.len() as u32 {
                        let d = run.index.read_document(id).unwrap().document;
                        if [&d.title, &d.text]
                            .iter()
                            .any(|f| crate::index::term_in(&crate::index::fold(f), term, mode))
                        {
                            want.push(id);
                        }
                    }
                    let got = w.term_slots(term, &plan, None, mode).unwrap();
                    assert_eq!(got, want, "{mode:?} {term:?}");
                    checked += 1;
                }
            }
            drop(w);
            std::fs::remove_file(&path).unwrap();
        }
        assert!(checked > 20, "{checked}");
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// `read_fields` returns the fields of `read_document` for small,
    /// compressed and large documents, and refuses a damaged payload.
    #[test]
    fn read_fields_matches_read_document_and_checks_the_payload() {
        let dir = std::env::temp_dir().join(format!("siftwake-fields-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut db = Database::open(&dir).unwrap();
        db.set_derived_indexes(false);
        let texts = [
            "kısa".to_owned(),
            "sıkışır kelime ".repeat(2_000),
            format!("büyük{} ", "ç".repeat(10)).repeat(40_000),
            String::new(),
            "işaretli-belge-zxq".to_owned(),
        ];
        let mutations: Vec<Mutation> = texts
            .iter()
            .enumerate()
            .map(|(n, text)| Mutation::Put {
                document: Document {
                    key: Key::new("shared", "files", &format!("{n:02}")),
                    title: format!("başlık {n}"),
                    text: text.clone(),
                    fields: BTreeMap::from([
                        ("mtime".into(), (1_000 + n as i64).into()),
                        ("rank".into(), (n as i64 * 3).into()),
                        ("tag".into(), format!("t{n}").into()),
                    ]),
                    links: vec![],
                },
                guard: Guard::Any,
            })
            .collect();
        db.commit(mutations).unwrap();
        db.flush().unwrap();
        let check = |db: &Database| {
            let run = db
                .runs
                .iter()
                .find(|r| r.source.kind == Kind::Run)
                .expect("flushed run");
            assert_eq!(run.index.len(), texts.len());
            let mut reader = crate::segment::FieldReader::default();
            for id in 0..run.index.len() as u32 {
                let document = run.index.read_document(id).unwrap().document;
                let rank = i64::from(id) * 3;
                let mut within = |field: &str, min, max| {
                    let range = crate::Range {
                        field: field.into(),
                        min,
                        max,
                    };
                    let ranges = [&range];
                    run.index.fields_within(id, ranges, &mut reader).unwrap()
                };
                assert!(within("rank", rank, rank), "slot {id}");
                assert!(!within("rank", rank + 1, i64::MAX));
                assert!(!within("rank", i64::MIN, rank - 1));
                assert!(!within("tag", i64::MIN, i64::MAX), "not a number");
                assert!(!within("none", i64::MIN, i64::MAX));
                assert_eq!(
                    run.index.read_fields(id).unwrap(),
                    document.fields,
                    "slot {id}"
                );
            }
        };
        check(&db);
        // Sealed, so the reopen below does not check every payload itself.
        db.maintain_idle().unwrap();
        check(&db);
        drop(db);
        // Damage one byte of the last document's text in the run's source.
        let marked = "işaretli-belge-zxq".as_bytes();
        let mut damaged = false;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "swdb") {
                let mut bytes = std::fs::read(&path).unwrap();
                if let Some(at) = bytes.windows(marked.len()).position(|w| w == marked) {
                    bytes[at + marked.len() - 1] ^= 1;
                    std::fs::write(&path, bytes).unwrap();
                    damaged = true;
                    break;
                }
            }
        }
        assert!(damaged, "marker not found in a source file");
        let mut db = Database::open(&dir).unwrap();
        db.set_derived_indexes(false);
        let run = db
            .runs
            .iter()
            .find(|r| r.source.kind == Kind::Run)
            .expect("sealed run");
        let last = texts.len() as u32 - 1;
        assert!(run.index.read_document(last).is_err());
        assert!(run.index.read_fields(last).is_err());
        let mut reader = crate::segment::FieldReader::default();
        let mut within = |id| {
            let range = crate::Range {
                field: "rank".into(),
                min: i64::MIN,
                max: i64::MAX,
            };
            let ranges = [&range];
            run.index.fields_within(id, ranges, &mut reader)
        };
        assert!(within(0).unwrap());
        assert!(matches!(within(last), Err(Error::Damaged(_))));
        assert!(within(1).unwrap(), "after a damaged one");
        assert_eq!(run.index.read_fields(0).unwrap()["tag"], "t0");
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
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
                let stats = crate::segment::words_build::build(
                    &run.index,
                    &target,
                    binding,
                    budget,
                    |_, _| {},
                )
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
