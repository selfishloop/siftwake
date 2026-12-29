use crate::CancelToken;
use crate::format::{self, Change};
use crate::index::Index;
use crate::manifest::{self, Active, Kind, Manifest, Publication, Source};
use crate::segment::{Builder, DiskIndex};
use crate::{
    Error, Guard, Key, Mutation, Options, Page, Query, Result, Stats, StoredDocument, validate_doc,
    validate_key,
};
use origins::Origins;
mod background_revision;
mod content_support;
mod derived;
pub(crate) mod maintenance;
mod open_masks;
mod origins;
mod payload_dict;
mod revisions;
mod saved_masks;
pub use content_support::{ContentStats, MaintenanceStep};
#[cfg(test)]
mod small_merge_tests;
mod snapshot;
#[cfg(test)]
mod test_jobs;
pub use snapshot::{
    Snapshot, SnapshotAdmission, SnapshotPublication, SnapshotReader, SnapshotRelease,
};
mod backup;
mod integrity;
mod recover;
mod target;
pub use backup::BackupReport;
pub use integrity::{CheckReport, DamagedDocument};
pub use recover::{RecoverReport, recover};
mod ahead;
mod light;
mod light_flush;
mod profile;
pub use light::{ChunkedCommit, ChunkedCommitError};
pub use profile::{WriteFrame, WritePhase, WriteTrace};
mod first;
mod merge_all;
mod parts;
mod relevance;
mod stage_encoder;
mod streamed;
use crate::durable::{File, OpenOptions};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::collections::{BTreeSet, BinaryHeap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

type DeltaKey = Key;

fn remember_delta_key(shadow: &mut BTreeSet<DeltaKey>, key: &Key) -> DeltaKey {
    shadow.insert(key.clone());
    key.clone()
}

fn own_delta_key(key: &DeltaKey) -> Key {
    key.clone()
}

#[derive(Clone)]
struct Run {
    source: Source,
    index: Arc<DiskIndex>,
}

fn load_runs_parallel<T: Send>(
    sources: &[Source],
    workers: usize,
    load: impl Fn(Source) -> Result<T> + Sync,
) -> Result<Vec<T>> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let next = AtomicUsize::new(0);
    let work = || -> Result<Vec<(usize, T)>> {
        let mut result = Vec::new();
        loop {
            let n = next.fetch_add(1, Ordering::Relaxed);
            let Some(source) = sources.get(n) else { break };
            result.push((n, load(source.clone())?));
        }
        Ok(result)
    };
    let mut all = std::thread::scope(|scope| -> Result<Vec<(usize, T)>> {
        let handles: Vec<_> = (1..workers).map(|_| scope.spawn(work)).collect();
        let mut all = work();
        // Join every worker, even when another worker reported an error.
        for handle in handles {
            match handle.join() {
                Ok(Ok(values)) => {
                    if let Ok(all) = &mut all {
                        all.extend(values);
                    }
                }
                Ok(Err(e)) => all = Err(e),
                Err(_) => all = Err(Error::Poisoned),
            }
        }
        all
    })?;
    all.sort_unstable_by_key(|(n, _)| *n);
    Ok(all.into_iter().map(|(_, value)| value).collect())
}

fn load_strict_runs(dir: &Path, sources: Vec<Source>) -> Result<Vec<Run>> {
    if sources.len() > 1
        && sources.iter().all(|s| s.kind == Kind::Run)
        && let Some(permits) = first::Permits::try_acquire(2, None)?.filter(|p| p.0 == 2)
    {
        let outcomes = load_runs_parallel(&sources, permits.0, |source| {
            // Keep each result so fallback runs in manifest order.
            Ok(open_source_policy(dir, source, false, false))
        })?;
        drop(permits);
        return finish_strict_runs(dir, sources, outcomes);
    }
    sources
        .into_iter()
        .map(|s| open_source_policy(dir, s, false, true))
        .collect()
}

fn finish_strict_runs(
    dir: &Path,
    sources: Vec<Source>,
    outcomes: Vec<Result<Run>>,
) -> Result<Vec<Run>> {
    sources
        .into_iter()
        .zip(outcomes)
        .map(|(source, result)| match result {
            // The serial open revalidates the authoritative source before
            // it can repair any derived cache.
            Err(Error::Corrupt(_)) => open_source_policy(dir, source, false, true),
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                open_source_policy(dir, source, false, true)
            }
            result => result,
        })
        .collect()
}

struct Job {
    inputs: Vec<Source>,
    output_id: u64,
    handle: JoinHandle<Result<JobOutput>>,
    cancel: Option<Arc<maintenance::Control>>,
    revision: bool,
    /// Of a step of `merge_all`, which only a close gives up.
    stop: Option<Arc<maintenance::Control>>,
}
enum JobOutput {
    /// With where its slots came from, when the worker knows it.
    Replace(Run, Option<Origins>),
    Retire,
    Cancelled,
}

// Not feature-gated: maintenance workers mark themselves in every build; the
// lane only selects a slot where maintenance slots exist.
thread_local! {
    static LANE: std::cell::Cell<Lane> = const { std::cell::Cell::new(Lane::Writer) };
    /// This thread holds its lane's builder slot.
    static BUILDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Each lane owns one source-writer slot and one builder slot, so a commit
/// never queues behind a merge for either, nor short work behind long work.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Lane {
    /// The writer thread.
    Writer,
    /// Merges of any size and revisions.
    Large,
    /// Merges of small runs beside those, and WAL prefix flushes.
    Small,
    /// Steps of `merge_all`, longer than any other work.
    Whole,
}
/// Mark this worker thread as background maintenance.
pub(super) fn enter_lane(lane: Lane) {
    LANE.with(|l| l.set(lane));
}
fn lane() -> Lane {
    LANE.with(std::cell::Cell::get)
}
pub(crate) fn in_long_lane() -> bool {
    lane() == Lane::Whole
}
pub(crate) fn in_background_lane() -> bool {
    lane() != Lane::Writer
}

/// Runs a merge can still take (`mergeable`) at which a commit waits for one,
/// the small one if there is one.
const PENDING_RUN_LIMIT: usize = 20;

fn maintenance_workspace() -> Result<std::sync::MutexGuard<'static, ()>> {
    // One source-frame staging workspace per lane.
    static WORKSPACES: [std::sync::Mutex<()>; 4] = [const { std::sync::Mutex::new(()) }; 4];
    let workspace = &WORKSPACES[lane() as usize];
    #[cfg(test)]
    if std::env::var_os("FDB_LOCK_TRACE").is_some() {
        eprintln!("source-workspace request {:?}", std::thread::current().id());
    }
    let guard = workspace
        .lock()
        .map_err(|_| Error::Invalid("maintenance workspace poisoned".into()))?;
    #[cfg(test)]
    if std::env::var_os("FDB_LOCK_TRACE").is_some() {
        eprintln!(
            "source-workspace acquired {:?}",
            std::thread::current().id()
        );
    }
    Ok(guard)
}

/// The one builder slot of this thread's lane with its share of the working
/// memory. The slot comes first: a worker that waits for it holds no memory,
/// so each background lane holds at most one share and a commit always finds
/// its own (see `write_budget`). Nested calls use the slot already held.
struct BuilderSlot {
    _working: crate::write_budget::WorkingScope,
    slot: Option<std::sync::MutexGuard<'static, ()>>,
}
impl BuilderSlot {
    fn enter() -> Result<Self> {
        static SLOTS: [std::sync::Mutex<()>; 4] = [const { std::sync::Mutex::new(()) }; 4];
        let slot = (!BUILDING.with(std::cell::Cell::get))
            .then(|| SLOTS[lane() as usize].lock())
            .transpose()
            .map_err(|_| Error::Invalid("builder workspace poisoned".into()))?;
        let working = crate::write_budget::WorkingScope::builder()?;
        BUILDING.with(|b| b.set(true));
        Ok(Self {
            _working: working,
            slot,
        })
    }
}
impl Drop for BuilderSlot {
    fn drop(&mut self) {
        if self.slot.is_some() {
            BUILDING.with(|b| b.set(false));
        }
    }
}

/// Most inputs of one automatic merge.
const MERGE_INPUTS: usize = 8;

/// Largest output of a merge.
#[derive(Clone, Copy)]
struct MergeSize {
    keys: usize,
    bytes: u64,
}
const LARGE_MERGE: MergeSize = MergeSize {
    keys: 100_000,
    bytes: 64 * 1024 * 1024,
};
/// Of a merge beside a larger one: over long before new commits pile up again.
const SMALL_MERGE: MergeSize = MergeSize {
    keys: 20_000,
    bytes: 4 * 1024 * 1024,
};

/// Runs of at most half the size that fit in one merge with a neighbour. The
/// others stay whatever a commit waits for, and a large database has many.
fn mergeable(sources: &[Source], blocked: &BTreeSet<u64>, size: MergeSize) -> usize {
    let fits = |a: &Source, b: &Source| {
        !blocked.contains(&b.id) && a.keys + b.keys <= size.keys && a.end + b.end <= size.bytes
    };
    (sources.iter().enumerate())
        .filter(|&(n, s)| {
            s.keys <= size.keys / 2
                && s.end <= size.bytes / 2
                && !blocked.contains(&s.id)
                && (n > 0 && fits(s, &sources[n - 1])
                    || sources.get(n + 1).is_some_and(|next| fits(s, next)))
        })
        .count()
}

/// Neighbouring runs to merge, the cheapest group per run it saves.
/// `blocked`: runs with damage a merge would run into, or in use by another.
fn select_merge(
    sources: &[Source],
    automatic: bool,
    blocked: &BTreeSet<u64>,
    size: MergeSize,
) -> Option<(usize, usize)> {
    // Runs that would fit in one merge with another of their kind must not
    // pile up, whatever their sizes: each keeps files open and costs searches.
    let backlog = mergeable(sources, blocked, size) >= PENDING_RUN_LIMIT;
    select_group(sources, automatic, backlog, blocked, size)
}
/// `select_merge`; with `backlog`, neighbours of any sizes that fit.
fn select_group(
    sources: &[Source],
    automatic: bool,
    backlog: bool,
    blocked: &BTreeSet<u64>,
    size: MergeSize,
) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, usize)> = None;
    for start in 0..sources.len().saturating_sub(1) {
        let (mut keys, mut bytes, mut min, mut max) = (0usize, 0u64, usize::MAX, 0usize);
        for (local, source) in sources[start..].iter().take(MERGE_INPUTS).enumerate() {
            if blocked.contains(&source.id) {
                break;
            }
            keys = keys.checked_add(source.keys)?;
            bytes = bytes.checked_add(source.end)?;
            min = min.min(source.keys.max(1));
            max = max.max(source.keys.max(1));
            if keys > size.keys || bytes > size.bytes {
                break;
            }
            let count = local + 1;
            // Automatic maintenance waits for four inputs of which none is
            // larger than the others together: whatever sizes commits have,
            // a key is then rewritten a logarithmic number of times. Explicit
            // maintenance can drain remaining smaller groups.
            let wanted = if automatic {
                backlog || (count >= 4 && max <= keys.max(count) - max)
            } else {
                count <= 4 && (backlog || max <= min.saturating_mul(4))
            };
            if count < 2 || !wanted {
                continue;
            }
            let end = start + count;
            if best.is_none_or(|(a, b, cost)| {
                (keys as u128) * ((b - a - 1) as u128) < (cost as u128) * ((count - 1) as u128)
            }) {
                best = Some((start, end, keys));
            }
        }
    }
    best.map(|(start, end, _)| (start, end))
}

#[cfg(test)]
mod merge_selection_tests {
    use super::*;
    fn sources(sizes: &[usize]) -> Vec<Source> {
        sizes
            .iter()
            .enumerate()
            .map(|(id, &keys)| Source {
                kind: Kind::Run,
                id: id as u64,
                end: (keys * 100) as u64,
                checksum: 0,
                sequence: id as u64,
                keys,
            })
            .collect()
    }
    #[test]
    fn automatic_merge_avoids_rewriting_large_run_and_explicit_merge_drains() {
        let runs = sources(&[40_000, 10_000, 10_000, 10_000]);
        assert_eq!(
            select_merge(&runs, true, &BTreeSet::new(), LARGE_MERGE),
            None
        );
        assert_eq!(
            select_merge(&runs, false, &BTreeSet::new(), LARGE_MERGE),
            Some((1, 4))
        );
        assert_eq!(
            select_merge(
                &sources(&[40_000, 10_000, 10_000, 10_000, 10_000]),
                true,
                &BTreeSet::new(),
                LARGE_MERGE
            ),
            Some((1, 5))
        );
        assert_eq!(
            select_merge(
                &sources(&[40_000, 40_000, 20_000]),
                false,
                &BTreeSet::new(),
                LARGE_MERGE
            ),
            Some((0, 3))
        );
        assert_eq!(
            select_merge(
                &sources(&[70_000, 70_000]),
                false,
                &BTreeSet::new(),
                LARGE_MERGE
            ),
            None
        );
        assert_eq!(
            select_merge(&[], false, &BTreeSet::new(), LARGE_MERGE),
            None
        );
        let mut huge = sources(&[1, 1]);
        huge[0].end = 64 * 1024 * 1024;
        assert_eq!(
            select_merge(&huge, false, &BTreeSet::new(), LARGE_MERGE),
            None
        );
    }
    /// Runs as large as a merge makes them, and small ones between two of
    /// them, do not count towards the limit at which commits wait.
    #[test]
    fn full_runs_are_not_waited_for() {
        let count = |sizes: &[usize]| mergeable(&sources(sizes), &BTreeSet::new(), LARGE_MERGE);
        assert_eq!(count(&[90_000; 40]), 0);
        assert_eq!(count(&[60_000; 40]), 0);
        assert_eq!(count(&[90_000, 20_000, 90_000, 1, 1, 1]), 3);
        assert_eq!(count(&[1; 25]), 25);
        assert_eq!(count(&[40_000, 40_000, 90_000]), 2);
        assert_eq!(count(&[1]), 0);
    }
    /// Commits of uneven sizes merge as soon as the largest is no larger than
    /// the others together; past the run limit any do, the cheapest first.
    #[test]
    fn uneven_runs_merge() {
        let none = BTreeSet::new();
        let group = |sizes: &[usize]| select_merge(&sources(sizes), true, &none, LARGE_MERGE);
        assert_eq!(group(&[40_000, 1, 40, 1]), None);
        assert_eq!(group(&[40_000, 1, 40, 1, 40]), Some((1, 5)));
        assert_eq!(group(&[37, 3, 20, 1]), None);
        assert_eq!(group(&[37, 3, 20, 1, 37]), Some((0, 5)));
        // Each four times the next: no group, until there are too many.
        let steep: Vec<usize> = (0..8).rev().map(|n| 4usize.pow(n)).collect();
        assert_eq!(group(&steep), None);
        let mut sizes = vec![40_000; 12];
        sizes.extend(&steep);
        let (start, end) = group(&sizes).unwrap();
        assert!(start >= 12 && end - start > 1);
        // Runs too large to merge are no backlog.
        let mut large = vec![90_000; 30];
        large.extend([1000, 1]);
        assert_eq!(group(&large), None);
    }
    #[test]
    fn uneven_commits_without_maintenance_keep_few_runs() {
        let dir = std::env::temp_dir().join(format!("fdb-uneven-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut db = Database::open(&dir).unwrap();
        let mut most = 0;
        for n in 0..120u64 {
            let count = [1, 37, 3, 20][n as usize % 4];
            db.commit((0..count).map(|k| crate::Mutation::Put {
                document: crate::Document {
                    key: Key::new("shared", "files", &format!("{}", (n * 40 + k) % 1000)),
                    title: String::new(),
                    text: format!("belge {n}"),
                    fields: Default::default(),
                    links: vec![],
                },
                guard: crate::Guard::Any,
            }))
            .unwrap();
            most = most.max(db.runs.len());
        }
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
        // Where a commit waits for the merge, however slow the machine is.
        assert!(most <= PENDING_RUN_LIMIT + 1, "{most} runs");
    }
}

/// Which slots of each run a newer run hides. A mask costs at most one bit
/// per record, so it is always kept: a search that has to find the hidden
/// slots again looks up every key of every newer run.
#[derive(Default, Clone)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
struct MaskCache {
    entries: Vec<MaskEntry>,
}
#[derive(Clone)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
struct MaskEntry {
    source: u64,
    /// The newest run looked at. Appended runs come after it.
    through: u64,
    /// Keys of the active WAL are hidden too (published snapshots only).
    shadow: bool,
    mask: HiddenMask,
}
#[derive(Clone)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
enum HiddenMask {
    Sparse(Box<[u32]>),
    Dense(Box<[u64]>),
}
impl MaskCache {
    fn includes_shadow(&self, source: u64) -> bool {
        self.entries.iter().any(|e| e.source == source && e.shadow)
    }
    /// Whether no slot of the run is hidden: by any run through `newest`, nor
    /// by the active WAL unless that is empty (`no_shadow`).
    fn hides_nothing(&self, source: u64, newest: u64, no_shadow: bool) -> bool {
        let entry = self.entries.iter().find(|e| e.source == source);
        entry.is_some_and(|e| {
            e.through == newest
                && (e.shadow || no_shadow)
                && matches!(&e.mask, HiddenMask::Sparse(ids) if ids.is_empty())
        })
    }
    /// Adds the run's hidden slots to `mask`; the newest run they cover and
    /// whether they cover the active WAL. None when nothing is known.
    fn apply(&self, source: u64, mask: &mut [u64]) -> Option<(u64, bool)> {
        let entry = self.entries.iter().find(|e| e.source == source)?;
        match &entry.mask {
            HiddenMask::Sparse(ids) => {
                for &id in ids.iter() {
                    mask[id as usize / 64] |= 1 << (id % 64);
                }
            }
            HiddenMask::Dense(bits) => {
                for (out, bits) in mask.iter_mut().zip(bits.iter()) {
                    *out |= bits;
                }
            }
        }
        Some((entry.through, entry.shadow))
    }
    fn remember(&mut self, source: u64, through: u64, shadow: bool, mask: &[u64]) {
        let count: usize = mask.iter().map(|word| word.count_ones() as usize).sum();
        let mask = if count * 4 < mask.len() * 8 {
            let mut ids = Vec::with_capacity(count);
            for (word, &bits) in mask.iter().enumerate() {
                let mut bits = bits;
                while bits != 0 {
                    ids.push((word * 64 + bits.trailing_zeros() as usize) as u32);
                    bits &= bits - 1;
                }
            }
            HiddenMask::Sparse(ids.into())
        } else {
            HiddenMask::Dense(mask.into())
        };
        self.entries.retain(|e| e.source != source);
        self.entries.push(MaskEntry {
            source,
            through,
            shadow,
            mask,
        });
    }
    /// A merge replaced `inputs` with `output` (None: nothing was left).
    /// Older runs stay hidden by the same keys. Their masks cover the output
    /// only when they covered every input; otherwise they go back to the run
    /// before the inputs and the next search looks at the output.
    fn replaced(&mut self, before: Option<u64>, inputs: &[Source], output: Option<u64>) {
        self.entries
            .retain(|e| inputs.iter().all(|input| input.id != e.source));
        for entry in &mut self.entries {
            let Some(at) = inputs.iter().position(|input| input.id == entry.through) else {
                continue;
            };
            let covered = output.filter(|_| at + 1 == inputs.len());
            // A run older than the inputs has at least itself before them.
            entry.through = covered.or(before).unwrap_or(entry.source);
        }
    }
}

/// One exclusive owner. Background merge workers never publish manifests.
pub struct Database {
    dir: PathBuf,
    _lock: Arc<DirLock>,
    log: File,
    active: Active,
    generation: u64,
    next_id: u64,
    sequence: u64,
    count: usize,
    runs: Vec<Run>,
    retired: Vec<(Source, std::sync::Weak<DiskIndex>)>,
    shadow: BTreeSet<DeltaKey>,
    delta_bytes: usize,
    options: Options,
    job: Option<Job>,
    /// A merge of small new runs while `job` or a revision is running, so
    /// that commits need not wait for those.
    small_job: Option<Job>,
    merge_all: Option<merge_all::Request>,
    /// Merges of full runs that maintenance begins by itself.
    large_merges: merge_all::Automatic,
    /// `LARGE_MERGE`; tests make it small.
    large_merge: MergeSize,
    /// `streamed::part_rows`.
    part_rows: usize,
    background_revision: background_revision::State,
    revision_reclamation: bool,
    revision_responsive: bool,
    maintenance_activity: Arc<maintenance::Activity>,
    poisoned: bool,
    /// I/O error of background work a commit came across; the next maintenance
    /// call reports it.
    background_error: Option<Error>,
    mask_cache: std::sync::Mutex<MaskCache>,
    /// The runs whose masks are on disk (`saved_masks`). None: never saves.
    saved_masks: Option<Vec<Source>>,
    snapshot_context: Option<Arc<snapshot::Context>>,
    light: BTreeMap<Arc<Key>, light::LightRow>,
    streamed_wal_layer: bool,
    light_flush: Option<light_flush::Pending>,
    write_profile: Option<profile::CaptureHandle>,
    pub(crate) syncers: crate::durable::Syncers,
    helpers: crate::helpers::Helpers,
    derived: derived::State,
    integrity: integrity::State,
    /// Runs a merge or revision found damaged. They stay as they are: their
    /// sound documents are served, and maintenance goes on without them.
    damaged_runs: BTreeSet<u64>,
    /// `Options::sorted_fields`, taken out of `options` at open so snapshot
    /// views share it without copying.
    sorted_fields: Arc<[String]>,
    /// The database holds a document above `LEGACY_DOCUMENT_BYTES`; every
    /// publication uses manifest version 4.
    large_documents: bool,
}

fn open_source(dir: &Path, source: Source, legacy_unknown: bool) -> Result<Run> {
    open_source_policy(dir, source, legacy_unknown, true)
}
fn open_source_policy(
    dir: &Path,
    source: Source,
    legacy_unknown: bool,
    repair: bool,
) -> Result<Run> {
    open_source_with(dir, source, legacy_unknown, repair, None, None)
}
/// Open a run whose source and index this thread has just written: neither
/// is read back (see `open_source_with` and `DiskIndex::from_written`).
fn open_source_built(dir: &Path, source: Source, index: DiskIndex) -> Result<Run> {
    open_source_with(dir, source, true, true, Some(index), None)
}
/// `open_source_built` with the source handle its writer kept.
fn open_source_leased(
    dir: &Path,
    source: Source,
    index: DiskIndex,
    lease: crate::segment::SourceLease,
) -> Result<Run> {
    open_source_with(dir, source, true, true, Some(index), Some(lease))
}

/// Sealed open of every run, side by side; anything unexpected takes the
/// strict open, one run after another: it may rebuild derived files.
fn load_sealed_runs(dir: &Path, sources: Vec<Source>) -> Result<Vec<Run>> {
    let (tried, _) = ahead::side_by_side(&sources, |source| sealed_run(dir, source));
    (sources.into_iter().zip(tried))
        .map(|(source, tried)| finish_sealed_run(dir, source, tried))
        .collect()
}
fn open_source_sealed(dir: &Path, source: Source) -> Result<Run> {
    let tried = sealed_run(dir, &source);
    finish_sealed_run(dir, source, tried)
}
/// The strict open's verified result is sealed for the next sealed open.
fn finish_sealed_run(dir: &Path, source: Source, tried: Result<Option<Run>>) -> Result<Run> {
    use crate::segment::seal;
    if source.kind != Kind::Run {
        return open_source_policy(dir, source, false, true);
    }
    let seal_path = source.path(dir, seal::SUFFIX);
    match tried {
        Ok(Some(run)) => {
            #[cfg(test)]
            sealed_tests::SEALED_RUNS.with(|n| n.set(n.get() + 1));
            return Ok(run);
        }
        Ok(None) => {}
        Err(Error::Corrupt(_)) => {}
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let run = open_source_policy(dir, source, false, true)?;
    // Best effort: a failed seal write only means the next open is strict.
    let target = run.source.path(dir, "idx");
    if run.index.prepare_open_checks(&target).is_ok() {
        let _ = run.index.write_seal(&seal_path);
    }
    Ok(run)
}

fn sealed_run(dir: &Path, source: &Source) -> Result<Option<Run>> {
    let seal_path = source.path(dir, crate::segment::seal::SUFFIX);
    if source.kind != Kind::Run || !seal_path.exists() {
        return Ok(None);
    }
    let file = crate::segment::SourceLease::open(&source.path(dir, "fdb"), true)?;
    if file.metadata()?.len() != source.end {
        return Err(Error::Corrupt("immutable source length mismatch".into()));
    }
    let mut magic = [0; 8];
    crate::segment::read_at(&file, 0, &mut magic)?;
    if !format::is_native(&magic) {
        return Ok(None);
    }
    let mut index = DiskIndex::open_sealed(
        &source.path(dir, "idx"),
        (source.end, source.checksum),
        &seal_path,
    )?;
    if index.len() != source.keys || index.sequence != source.sequence {
        return Err(Error::Corrupt("manifest/index identity mismatch".into()));
    }
    index.bind_text_source(source.path(dir, "fdb"), file)?;
    attach_words(dir, source, &mut index);
    attach_order(dir, source, &mut index);
    Ok(Some(Run {
        source: source.clone(),
        index: Arc::new(index),
    }))
}

fn open_source_with(
    dir: &Path,
    mut source: Source,
    legacy_unknown: bool,
    repair: bool,
    prebuilt: Option<DiskIndex>,
    lease: Option<crate::segment::SourceLease>,
) -> Result<Run> {
    let mut file = match lease {
        Some(lease) => lease,
        None => {
            crate::segment::SourceLease::open(&source.path(dir, "fdb"), source.kind == Kind::Run)?
        }
    };
    if source.kind == Kind::Run && file.metadata()?.len() != source.end {
        return Err(Error::Corrupt("immutable source length mismatch".into()));
    }
    // A run whose index was built from the entries just written: the writer
    // read every frame back, compared it with the bytes written and took the
    // source CRC from the file, and the entries were validated before they
    // were written. Its source is not read and validated a second time.
    let written = prebuilt.is_some() && source.kind == Kind::Run;
    let checked_sequence = if written {
        Some(source.sequence)
    } else if source.kind == Kind::Run && !legacy_unknown {
        let mut magic = [0; 8];
        crate::segment::read_at(&file, 0, &mut magic)?;
        if format::is_native(&magic) {
            let (sequence, count) =
                format::check_native_prefix(&mut file, source.end, source.checksum)?;
            if sequence != source.sequence || count != source.keys {
                return Err(Error::Corrupt("manifest/source identity mismatch".into()));
            }
            Some(sequence)
        } else {
            None
        }
    } else {
        None
    };
    let already_checked = checked_sequence.is_some();
    let checksum = if !already_checked && (legacy_unknown || true) {
        let checksum = format::prefix_crc(&mut file, source.end)?;
        if !legacy_unknown && checksum != source.checksum {
            return Err(Error::Corrupt("source checkpoint checksum mismatch".into()));
        }
        checksum
    } else {
        source.checksum
    };
    source.checksum = checksum;
    let target = source.path(dir, "idx");
    let opened_index = if let Some(index) = prebuilt {
        // The handle the builder opened (renamed to `target`); its header
        // must bind this source.
        if index.header_binding()? != (source.end, checksum) {
            return Err(Error::Corrupt("segment/checkpoint binding mismatch".into()));
        }
        Ok(index)
    } else {
        if !repair {
            DiskIndex::open_existing(&target, Some((source.end, checksum)))
        } else {
            DiskIndex::open(&target, Some((source.end, checksum)))
        }
    };
    let mut index = match opened_index {
        Ok(index) => Some(index),
        Err(e) if !repair => return Err(e),
        Err(Error::Corrupt(_)) => None,
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mut builder = None;
    let rebuilt_sequence = if index.is_none() && source.kind == Kind::Run {
        let mut magic = [0; 8];
        crate::segment::read_at(&file, 0, &mut magic)?;
        if format::is_native(&magic) {
            let (built, sequence) =
                Builder::from_native(&target, &mut file, source.end, checksum, true)?;
            builder = Some(built);
            Some(sequence)
        } else {
            None
        }
    } else {
        None
    };
    let sequence = if let Some(sequence) = checked_sequence
        .filter(|_| index.is_some())
        .or(rebuilt_sequence)
    {
        sequence
    } else {
        format::replay_prefix_changes(&mut file, source.end, |seq, change| {
            if index.as_ref().is_some_and(|i| i.sequence != seq) {
                return Err(Error::Corrupt("source/index sequence mismatch".into()));
            }
            if index.is_none() && builder.is_none() {
                builder = Some(Builder::new(&target, seq, source.end, checksum)?);
            }
            if let Some(change) = change {
                match change {
                    Change::Put { stored } => {
                        validate_doc(&stored.document)
                            .map_err(|e| Error::Corrupt(e.to_string()))?;
                        if stored.version == 0 || stored.version > seq {
                            return Err(Error::Corrupt("invalid checkpoint version".into()));
                        }
                        if let Some(b) = &mut builder {
                            b.add(&stored)?;
                        }
                    }
                    Change::Delete { key } => {
                        if source.kind == Kind::Legacy {
                            return Err(Error::Corrupt("legacy checkpoint tombstone".into()));
                        }
                        validate_key(&key).map_err(|e| Error::Corrupt(e.to_string()))?;
                        if let Some(b) = &mut builder {
                            b.add_delete(&key)?;
                        }
                    }
                }
            }
            Ok(())
        })?
    };
    if let Some(b) = builder {
        index = Some(b.finish()?);
    }
    let index = index.ok_or_else(|| Error::Corrupt("missing checkpoint index".into()))?;
    if index.sequence != sequence {
        return Err(Error::Corrupt("source/index sequence mismatch".into()));
    }
    if !legacy_unknown && (index.len() != source.keys || sequence != source.sequence) {
        return Err(Error::Corrupt("manifest/source identity mismatch".into()));
    }
    let index = {
        let mut index = index;
        index.enable_paging(&target)?;
        index
    };
    source.sequence = sequence;
    source.keys = index.len();
    let index = {
        let mut index = index;
        index.bind_text_source(source.path(dir, "fdb"), file)?;
        index
    };
    let index = {
        let mut index = index;
        // A dictionary its writer attached is not looked up again, and a run
        // written here has no mtime order yet (only maintenance writes one):
        // each lookup costs an open, slow on Windows even for a missing file.
        if index.word_index().is_none() {
            attach_words(dir, &source, &mut index);
        }
        if !written {
            attach_order(dir, &source, &mut index);
        }
        index
    };
    Ok(Run {
        source,
        index: Arc::new(index),
    })
}

fn word_binding(source: &Source, index: &DiskIndex) -> crate::segment::words::Binding {
    crate::segment::words::Binding {
        run: source.id,
        end: source.end,
        checksum: source.checksum,
        sequence: source.sequence,
        slots: index.len() as u64,
    }
}

/// Derived cache: a missing, stale or unreadable dictionary leaves the run
/// on the trigram path and never fails the open. A damaged file is noted, as
/// one found damaged in use: hosts learn why searches are slower.
fn attach_words(dir: &Path, source: &Source, index: &mut DiskIndex) {
    if source.kind != Kind::Run {
        return;
    }
    let path = source.path(dir, crate::segment::words::SUFFIX);
    let binding = word_binding(source, index);
    let loaded = crate::segment::words::WordIndex::load(&path, binding);
    if matches!(loaded, Err(Error::Corrupt(_)))
        && crate::segment::words::WordIndex::damaged_file(&path, binding)
    {
        index.mark_damaged(crate::segment::DAMAGED_WORDS);
    }
    if let Ok(mut words) = loaded {
        // A dictionary written without gram lists may have them in a gram
        // file from maintenance; a missing or stale one leaves the word scan.
        if !words.has_grams() {
            let grams = source.path(dir, crate::segment::words::GRAMS_SUFFIX);
            match crate::segment::words::GramFile::load(&grams, &words) {
                Ok(g) => words.attach_grams(g),
                Err(Error::Corrupt(_))
                    if crate::segment::words::GramFile::damaged_file(&grams, &words) =>
                {
                    index.mark_damaged(crate::segment::DAMAGED_GRAMS);
                }
                Err(_) => {}
            }
        }
        index.set_words(words);
    }
}

/// The mtime order of a merge output from its inputs' order columns, with
/// no document read: `maps` gives each live input slot its output slot.
/// Written beside the output for a reopen. None when an input has no
/// columns or the file is not written: maintenance builds it as before.
fn merged_order(
    dir: &Path,
    source: &Source,
    built: &DiskIndex,
    inputs: &[Run],
    maps: &[Vec<u32>],
) -> Option<crate::segment::order::OrderIndex> {
    let mut values = vec![i64::MIN; built.len()];
    let mut live = Vec::new();
    for (run, map) in inputs.iter().zip(maps) {
        let mut columns = run.index.order_columns().ok()??;
        for (slot, &output) in map.iter().enumerate() {
            if output == u32::MAX {
                continue;
            }
            *values.get_mut(output as usize)? = columns.value(slot as u32).ok()?;
            live.push(output);
        }
    }
    let path = source.path(dir, crate::segment::order::SUFFIX);
    let binding = word_binding(source, built);
    crate::segment::order::write(&path, binding, values, live).ok()?;
    // Read from its file: the columns of a large run are not kept in memory.
    crate::segment::order::OrderIndex::load(&path, binding).ok()
}

/// Derived cache: a missing, stale or unreadable order leaves the run on the
/// exhaustive ranked path and never fails the open.
fn attach_order(dir: &Path, source: &Source, index: &mut DiskIndex) {
    if source.kind != Kind::Run {
        return;
    }
    let path = source.path(dir, crate::segment::order::SUFFIX);
    let binding = word_binding(source, index);
    match crate::segment::order::OrderIndex::load(&path, binding) {
        Ok(order) => {
            index.set_order(order);
        }
        Err(Error::Corrupt(_))
            if crate::segment::order::OrderIndex::damaged_file(&path, binding) =>
        {
            index.mark_damaged(crate::segment::DAMAGED_ORDER);
        }
        Err(_) => {}
    }
}

impl Database {
    /// Bytes of attached mtime order caches in this handle.
    pub(crate) fn order_index_bytes(&self) -> u64 {
        self.runs.iter().filter_map(|r| r.index.order_bytes()).sum()
    }

    /// Writers give their new runs mtime order columns from the documents
    /// they already hold: an mtime-ranked query then stops early on a run
    /// that maintenance has not reached yet.
    fn writer_order(&self) -> bool {
        !self.derived.disabled && self.sorted_fields.iter().any(|f| f == "mtime")
    }

    /// The SWSRT001 cache of `field` for one run, if usable.
    fn sorted_cache(
        &self,
        run: &Run,
        field: &str,
    ) -> Option<Arc<crate::segment::order::OrderIndex>> {
        if run.source.kind != Kind::Run {
            return None;
        }
        run.index.sorted(
            field,
            || {
                run.source
                    .path(&self.dir, &crate::segment::order::field_suffix(field))
            },
            word_binding(&run.source, &run.index),
        )
    }

    /// `Options::sorted_fields` of this open.
    pub fn sorted_fields(&self) -> &[String] {
        &self.sorted_fields
    }

    /// Bytes of field order caches loaded in this handle by earlier queries.
    pub(crate) fn sorted_index_bytes(&self) -> u64 {
        self.runs.iter().map(|r| r.index.sorted_bytes()).sum()
    }

    /// Remove order caches of fields not in `Options::sorted_fields`:
    /// SWORD001 when `mtime` is not listed, and SWSRT001 files whose field
    /// name is not listed or cannot be read. Caches are derived, so a file
    /// left by an interrupted removal is never used for an unlisted field
    /// and is removed by the next maintenance.
    pub(crate) fn remove_unlisted_order_caches(&self) -> Result<usize> {
        let mtime = self.sorted_fields.iter().any(|f| f == "mtime");
        let mut removed = 0;
        let mut forgotten = BTreeSet::new();
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some((_, _, suffix)) = crate::reclaim::owned(name) else {
                continue;
            };
            let unlisted = if suffix == crate::segment::order::SUFFIX {
                !mtime
            } else if suffix.starts_with("sort-") {
                match crate::segment::order::read_field_name(&path)? {
                    Some(field) if self.sorted_fields.contains(&field) => false,
                    Some(field) => {
                        forgotten.insert(field);
                        true
                    }
                    None => true,
                }
            } else {
                false
            };
            if unlisted {
                match crate::durable::remove(&path) {
                    Ok(()) => {
                        removed += 1;
                        #[cfg(test)]
                        crate::reclaim::after_cache_removal();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        for field in &forgotten {
            for run in &self.runs {
                run.index.forget_sorted(field);
            }
        }
        Ok(removed)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WordIndexReport {
    /// Immutable runs in the current view.
    pub runs: u64,
    /// Runs whose dictionary is attached to this open handle.
    pub attached: u64,
    /// Attached dictionaries with gram lists: substring terms on the other
    /// runs scan every word until maintenance builds them.
    pub with_grams: u64,
    /// Valid dictionaries on disk that attach on the next open.
    pub ready_after_reopen: u64,
    pub built: crate::segment::WordBuildStats,
}

impl Database {
    /// Experimental: write missing word dictionaries for current runs. They
    /// are used after the next open; this handle keeps its trigram choice.
    pub(crate) fn prepare_word_indexes(&mut self) -> Result<WordIndexReport> {
        self.healthy()?;
        let _reader = self.maintenance_activity.read();
        let mut report = WordIndexReport::default();
        for run in &self.runs {
            if run.source.kind != Kind::Run {
                continue;
            }
            report.runs += 1;
            if let Some(words) = run.index.word_index() {
                report.attached += 1;
                report.with_grams += u64::from(words.has_grams());
                continue;
            }
            let path = run.source.path(&self.dir, crate::segment::words::SUFFIX);
            let binding = word_binding(&run.source, &run.index);
            if crate::segment::words::WordIndex::load(&path, binding).is_ok() {
                report.ready_after_reopen += 1;
                continue;
            }
            let stats = run.index.build_words(&path, binding)?;
            crate::segment::words::WordIndex::load(&path, binding)?;
            report.ready_after_reopen += 1;
            let b = &mut report.built;
            b.documents += stats.documents;
            b.tokens += stats.tokens;
            b.grams += stats.grams;
            b.word_postings += stats.word_postings;
            b.gram_postings += stats.gram_postings;
            b.bytes += stats.bytes;
            for (total, part) in b.phase_us.iter_mut().zip(stats.phase_us) {
                *total += part;
            }
        }
        Ok(report)
    }
    /// Bytes of attached word dictionaries in this handle.
    pub(crate) fn word_index_bytes(&self) -> u64 {
        self.runs.iter().filter_map(|r| r.index.word_bytes()).sum()
    }
}

fn reused_builder(dir: &Path, source: &Source) -> Result<Builder> {
    let mut file = File::open(source.path(dir, "fdb"))?;
    let (builder, found) = Builder::from_native(
        &source.path(dir, "idx"),
        &mut file,
        source.end,
        source.checksum,
        false,
    )?;
    if found != source.sequence {
        return Err(Error::Corrupt("reused source sequence".into()));
    }
    Ok(builder)
}

/// Like write_run_prepared, for a prepare step that builds the run's index:
/// the built handle is used instead of opening the index a second time.
fn write_run_built<E: format::SourceEntry>(
    dir: &Path,
    id: u64,
    sequence: u64,
    dict: Option<&crate::payload::Dict>,
    changes: impl Iterator<Item = Result<E>>,
    prepare: impl FnOnce(&Source) -> Result<DiskIndex>,
) -> Result<Run> {
    write_run_ready(dir, id, sequence, dict, changes, |source| {
        let index = prepare(source)?;
        open_source_built(dir, source.clone(), index).map(Some)
    })
}
#[cfg_attr(not(test), allow(dead_code))]
fn write_run_prepared(
    dir: &Path,
    id: u64,
    sequence: u64,
    changes: impl Iterator<Item = Result<Change>>,
    prepare: impl FnOnce(&Source) -> Result<()>,
) -> Result<Run> {
    write_run_ready(dir, id, sequence, None, changes, |source| {
        prepare(source)?;
        Ok(None)
    })
}

/// Like write_run_built, for commits and delta flushes (at most 10,000
/// entries): the builder's records come from the entries as they are written,
/// so the new source is not read back and parsed a second time.
/// The merged run's word dictionary from its inputs' dictionaries, without
/// reading documents, with its gram lists: substring terms on a run without
/// them scan every word until maintenance builds them. An input without a
/// dictionary leaves the output to maintenance, which builds it from the
/// documents.
fn write_merged_words(
    dir: &Path,
    source: &Source,
    built: &DiskIndex,
    inputs: &[Run],
    maps: &[Vec<u32>],
) -> Result<()> {
    match prepare_merged_words(dir, source.id, inputs, maps, built.len() as u64)? {
        Some(pending) => finish_merged_words(pending, dir, source, built),
        None => Ok(()),
    }
}

/// A merge's word dictionary and gram lists, written from the inputs'
/// dictionaries and the merge maps beside the merge's copy: only their
/// headers, which bind them to the new run, wait for its source and index.
struct MergedWordsPending {
    records: crate::segment::words_build::PendingRecords,
    grams: crate::segment::words_build::PreparedGrams,
    tokens: u64,
    table_crc: u32,
}

/// Threads beside its own that a check of every file may use.
const CHECK_HELPERS: usize = 3;

/// `None` when an input has no dictionary: maintenance builds the output's
/// from its documents. `slots`: the merged run's slot count. An input
/// dictionary found damaged is the same as none: the partial output files
/// are removed and the merge goes on without them.
fn prepare_merged_words(
    dir: &Path,
    id: u64,
    inputs: &[Run],
    maps: &[Vec<u32>],
    slots: u64,
) -> Result<Option<MergedWordsPending>> {
    match prepare_merged_words_from(dir, id, inputs, maps, slots) {
        Err(Error::Corrupt(_)) => {
            for suffix in [
                crate::segment::words::SUFFIX,
                crate::segment::words::GRAMS_SUFFIX,
            ] {
                // The output run's name, as `Source::path` gives it.
                let _ = std::fs::remove_file(dir.join(format!("run-{id:016x}.{suffix}")));
            }
            Ok(None)
        }
        other => other,
    }
}

fn prepare_merged_words_from(
    dir: &Path,
    id: u64,
    inputs: &[Run],
    maps: &[Vec<u32>],
    slots: u64,
) -> Result<Option<MergedWordsPending>> {
    let mut streams = Vec::with_capacity(inputs.len());
    let mut bound = 0;
    for (run, map) in inputs.iter().zip(maps) {
        let Some(words) = run.index.word_index() else {
            return Ok(None);
        };
        if words.slots() != map.len() as u64 {
            return Err(Error::Corrupt("merge word dictionary slots".into()));
        }
        bound += words.tokens();
        streams.push((words.records(), map.as_slice()));
    }
    let output = Source {
        kind: Kind::Run,
        id,
        end: 0,
        checksum: 0,
        sequence: 0,
        keys: 0,
    };
    let mut grams = crate::segment::words_build::GramCollector::new(
        &output.path(dir, crate::segment::words::GRAMS_SUFFIX),
        crate::segment::words_build::SORT_BUDGET,
        bound,
    )?;
    // The words are written once; their gram lists are collected on a second
    // thread as the words are written.
    let (sender, receiver) = std::sync::mpsc::sync_channel(4);
    let lane = lane();
    std::thread::scope(|scope| {
        let collector = std::thread::Builder::new()
            .name("fdb-merge-grams".into())
            .spawn_scoped(scope, move || {
                enter_lane(lane);
                crate::segment::words_build::WordBatches::collect(receiver, &mut grams)?;
                grams.prepare()
            })?;
        let records = crate::segment::words_build::write_records(
            &mut crate::segment::words_build::Collecting {
                inner: crate::segment::words_build::MergedWords::new(streams)?,
                grams: crate::segment::words_build::WordBatches::new(sender),
            },
            &output.path(dir, crate::segment::words::SUFFIX),
            slots,
        );
        let grams = collector
            .join()
            .map_err(|_| Error::Invalid("merge gram thread panicked".into()))?;
        // A collector error ends the batches; it is the cause to report.
        let (records, grams) = match (records, grams) {
            (Ok(records), Ok(grams)) => (records, grams),
            (_, Err(e)) | (Err(e), _) => return Err(e),
        };
        Ok(Some(MergedWordsPending {
            tokens: records.tokens(),
            table_crc: records.table_crc(),
            records,
            grams,
        }))
    })
}

fn finish_merged_words(
    pending: MergedWordsPending,
    dir: &Path,
    source: &Source,
    built: &DiskIndex,
) -> Result<()> {
    let binding = word_binding(source, built);
    pending.records.finish(binding)?;
    pending.grams.finish(
        &source.path(dir, crate::segment::words::GRAMS_SUFFIX),
        binding,
        pending.tokens,
        pending.table_crc,
    )?;
    Ok(())
}

/// The run of a commit or delta flush: source and index from `changes`
/// (`records`: each key's record ID), and the run's word dictionary from the
/// commit's documents in memory, word records only (maintenance adds the
/// gram lists). The dictionary's records are written on their own thread
/// while the source and index are written; its header, which binds it to the
/// run, after the index exists and before the run is opened, so the open
/// attaches it. `words` is None with derived indexes off. `order`: the
/// writer's mtime columns, held in memory until maintenance writes them.
#[allow(clippy::too_many_arguments)]
fn write_commit_run<E: Recorded>(
    dir: &Path,
    id: u64,
    sequence: u64,
    changes: impl Iterator<Item = Result<E>>,
    index: &Index,
    words: Option<crate::segment::words_build::WordPairs>,
    records: &std::collections::BTreeMap<Key, u32>,
    order: Option<crate::segment::order::OrderIndex>,
) -> Result<Run> {
    let pending = match words {
        None => None,
        Some(words) => {
            let ids = index.checkpoint_ids(records)?;
            let slots = records.len() as u64;
            let path = Source {
                kind: Kind::Run,
                id,
                end: 0,
                checksum: 0,
                sequence,
                keys: 0,
            }
            .path(dir, crate::segment::words::SUFFIX);
            Some(crate::helpers::run(move || {
                let mut groups = words.into_groups(ids.map())?;
                crate::segment::words_build::write_records(&mut groups, &path, slots)
            })?)
        }
    };
    write_run_recorded(dir, id, sequence, changes, |source, builder| {
        let mut built = builder.finish_delta(index, records)?;
        if let Some(pending) = pending {
            let _step = profile::step("run.words");
            let (_, words) = pending
                .join()
                .map_err(|_| Error::Invalid("commit word thread panicked".into()))??
                .finish_loaded(word_binding(source, &built))?;
            if let Some(words) = words {
                built.set_words(words);
            }
        }
        if let Some(order) = order {
            // Ignored if it does not list exactly the run's live slots.
            built.set_order(order);
        }
        Ok(built)
    })
}

/// A source entry whose run record is known when it is written: key and
/// version from the entry, offset/length/CRC from the bytes written.
pub(crate) trait Recorded: format::SourceEntry {
    fn written(&self, offset: u64, payload: &[u8]) -> Result<crate::segment::Written>;
}
impl Recorded for Change {
    fn written(&self, offset: u64, payload: &[u8]) -> Result<crate::segment::Written> {
        Ok(match self {
            Change::Put { stored } => {
                recorded_put(stored.document.key.clone(), stored.version, offset, payload)?
            }
            Change::Delete { key } => crate::segment::Written::Delete { key: key.clone() },
        })
    }
}
pub(crate) fn recorded_put(
    key: Key,
    version: u64,
    offset: u64,
    payload: &[u8],
) -> Result<crate::segment::Written> {
    Ok(crate::segment::Written::Put {
        key,
        offset,
        len: u32::try_from(payload.len())
            .map_err(|_| Error::Invalid("checkpoint entry too large".into()))?,
        checksum: format::crc(payload),
        version,
    })
}

fn write_run_recorded<E: Recorded>(
    dir: &Path,
    id: u64,
    sequence: u64,
    changes: impl Iterator<Item = Result<E>>,
    prepare: impl FnOnce(&Source, Builder) -> Result<DiskIndex>,
) -> Result<Run> {
    let mut entries = Vec::new();
    let step = profile::step("run.source");
    let mut read = None;
    let source = write_source_with(
        dir,
        id,
        sequence,
        None,
        changes,
        |offset, entry, payload| {
            entries.push(entry.written(offset, payload)?);
            Ok(())
        },
        |path| {
            read = Some(File::open(path)?);
            Ok(true)
        },
    )?;
    drop(step);
    let _builder = BuilderSlot::enter()?;
    let index = {
        let _step = profile::step("run.index");
        let builder = Builder::from_written(
            &source.path(dir, "idx"),
            sequence,
            source.end,
            source.checksum,
            entries.into_iter().map(Ok),
        )?;
        prepare(&source, builder)?
    };
    let _step = profile::step("run.open");
    let read = read.ok_or_else(|| Error::Corrupt("run source handle".into()))?;
    let lease = crate::segment::SourceLease::written(read);
    open_source_leased(dir, source, index, lease)
}

fn write_run_ready<E: format::SourceEntry>(
    dir: &Path,
    id: u64,
    sequence: u64,
    dict: Option<&crate::payload::Dict>,
    changes: impl Iterator<Item = Result<E>>,
    prepare: impl FnOnce(&Source) -> Result<Option<Run>>,
) -> Result<Run> {
    let source = write_source(dir, id, sequence, dict, changes, |_, _, _| Ok(()))?;
    // The large source Batch/encode buffers have been dropped before waiting.
    // Per lane, one source writer and one builder may overlap, never two of either.
    let _builder = BuilderSlot::enter()?;
    // Authoritative source is complete before its derived index is constructed.
    if let Some(run) = prepare(&source)? {
        return Ok(run);
    }
    open_source(dir, source, true)
}

/// Writes and syncs one unpublished run source; its CRC is read from the file.
/// With `dict` it is FDBLOG07: the entries must be encoded for it.
fn write_source<E: format::SourceEntry>(
    dir: &Path,
    id: u64,
    sequence: u64,
    dict: Option<&crate::payload::Dict>,
    changes: impl Iterator<Item = Result<E>>,
    written: impl FnMut(u64, &E, &[u8]) -> Result<()>,
) -> Result<Source> {
    write_source_with(dir, id, sequence, dict, changes, written, |_| Ok(false))
}
/// `write_source` that passes the file's path to `created` while it is empty.
/// It tells whether the source is used before its writer is closed.
fn write_source_with<E: format::SourceEntry>(
    dir: &Path,
    id: u64,
    sequence: u64,
    dict: Option<&crate::payload::Dict>,
    changes: impl Iterator<Item = Result<E>>,
    written: impl FnMut(u64, &E, &[u8]) -> Result<()>,
    created: impl FnOnce(&Path) -> Result<bool>,
) -> Result<Source> {
    let _workspace = maintenance_workspace()?;
    let mut source = Source {
        kind: Kind::Run,
        id,
        end: 0,
        checksum: 0,
        sequence,
        keys: 0,
    };
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(source.path(dir, "fdb"))?;
    let open = created(&source.path(dir, "fdb"))?;
    file.write_all(&format::source_head(dict))?;
    #[cfg(test)]
    if dict.is_some()
        && let Some(marker) = std::env::var_os("FDB_TEST_DICTIONARY_MARKER")
    {
        // Parks a merge after its FDBLOG07 head until the test kills it.
        file.sync_all()?;
        std::fs::write(marker, b"")?;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
    let appended = format::append_checkpoint_changes_with(&mut file, sequence, changes, written);
    if dict.is_some() {
        crate::payload::release_encoders();
    }
    appended?;
    source.end = file.metadata()?.len();
    source.checksum = format::prefix_crc(&mut file, source.end)?;
    // Finish the writer lifetime before binding the immutable source fingerprint.
    if open {
        crate::durable::close(file);
    } else {
        drop(file);
    }
    Ok(source)
}

struct MergeKeys<'a> {
    runs: &'a [Run],
    heap: BinaryHeap<Reverse<(Key, usize, u32)>>,
}
impl<'a> MergeKeys<'a> {
    fn new(runs: &'a [Run]) -> Result<Self> {
        let mut heap = BinaryHeap::new();
        for (n, run) in runs.iter().enumerate() {
            if run.index.len() != 0 {
                heap.push(Reverse((run.index.key(0)?, n, 0)));
            }
        }
        Ok(Self { runs, heap })
    }
}
impl Iterator for MergeKeys<'_> {
    type Item = Result<(usize, u32)>;
    fn next(&mut self) -> Option<Self::Item> {
        let Reverse((key, n, id)) = self.heap.pop()?;
        let mut same = vec![(n, id)];
        while self
            .heap
            .peek()
            .is_some_and(|Reverse((next, _, _))| next == &key)
        {
            let Reverse((_, n, id)) = self.heap.pop().unwrap();
            same.push((n, id));
        }
        let selected = *same.iter().max_by_key(|(n, _)| n).unwrap();
        for (n, id) in same {
            let next = id + 1;
            if (next as usize) < self.runs[n].index.len() {
                let key = match self.runs[n].index.key(next) {
                    Ok(key) => key,
                    Err(e) => {
                        self.heap.clear();
                        return Some(Err(e));
                    }
                };
                self.heap.push(Reverse((key, n, next)));
            }
        }
        Some(Ok(selected))
    }
}

impl Database {
    /// Diagnostic capacities only; does not include total process memory.
    pub(crate) fn index_memory_layout(&self) -> Result<Vec<crate::IndexMemoryLayout>> {
        self.healthy()?;
        Ok(self
            .runs
            .iter()
            .map(|run| run.index.memory_layout(run.source.id))
            .collect())
    }
    /// Open with default options: `Check::Sealed` (runs open from their
    /// seals; index blocks, term pages and documents are checked when they
    /// are read). Use [`Database::open_with_options`] for any other choice.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_options(dir, Options::default())
    }
    /// Open with `options`; see [`Options`] and [`crate::Check`].
    pub fn open_with_options(dir: impl AsRef<Path>, options: Options) -> Result<Self> {
        let sealed = options.check == crate::Check::Sealed;
        Self::open_policy(dir, options, sealed)
    }
    fn open_policy(dir: impl AsRef<Path>, mut options: Options, sealed: bool) -> Result<Self> {
        if options.max_delta_keys == 0 || options.max_delta_bytes == 0 {
            return Err(Error::Invalid("delta watermarks must be positive".into()));
        }
        crate::validate_sorted_fields(&options.sorted_fields)?;
        let dir = dir.as_ref();
        // Keep all publication/reclamation paths under the same resolved root
        // for which the database lock is acquired. An existing directory is
        // only resolved; a missing one is created first.
        let dir = match dir.canonicalize() {
            Ok(dir) => dir,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir_all(dir)?;
                dir.canonicalize()?
            }
            Err(e) => return Err(e.into()),
        };
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("LOCK"))?;
        lock.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => Error::Locked,
            std::fs::TryLockError::Error(e) => Error::Io(e),
        })?;
        // From here on: an open that fails below releases it as well.
        let lock = Arc::new(DirLock(lock));
        let (latest, maximum) = manifest::inventory(&dir)?;
        let mut next_id = maximum
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("generation overflow".into()))?;
        let (generation, publication) = if let Some(id) = latest {
            (id, manifest::read(&dir, id)?)
        } else {
            if maximum != 0 && !manifest::unfinished_creation(&dir)? {
                return Err(Error::Corrupt(
                    "source files exist without publication marker".into(),
                ));
            }
            let id = next_id;
            next_id += 1;
            let (_, active) = manifest::new_active(&dir, id, 0)?;
            let m = Manifest {
                version: 3,
                runs: vec![],
                active,
            };
            manifest::publish(&dir, id, &m)?;
            (id, Publication::Current(m))
        };
        let large_documents = matches!(
            &publication,
            Publication::Current(m) if m.version == manifest::LARGE_DOCUMENTS_VERSION
        );
        let (mut runs, active, legacy) = match publication {
            Publication::Legacy { end } => {
                let run = open_source(
                    &dir,
                    Source {
                        kind: Kind::Legacy,
                        id: generation,
                        end,
                        checksum: 0,
                        sequence: 0,
                        keys: 0,
                    },
                    true,
                )?;
                let active = Active {
                    id: generation,
                    end,
                    sequence: run.source.sequence,
                };
                (vec![run], active, true)
            }
            Publication::Current(m) => {
                let runs = if sealed {
                    load_sealed_runs(&dir, m.runs)?
                } else {
                    load_strict_runs(&dir, m.runs)?
                };
                (runs, m.active, false)
            }
        };
        let mut log = OpenOptions::new()
            .read(true)
            .write(true)
            .open(manifest::path(&dir, active.id, "fdb"))?;
        format::mark_compact(&mut log)?;
        let mut shadow = BTreeSet::new();
        #[allow(unused_mut)]
        let mut light: BTreeMap<Arc<Key>, light::LightRow> = BTreeMap::new();
        let sequence = format::replay_located(&mut log, active.end, |seq, batch, locations| {
            if batch.checkpoint {
                if seq != active.sequence || (!legacy && !batch.changes.is_empty()) {
                    return Err(Error::Corrupt("invalid active WAL checkpoint".into()));
                }
                return Ok(());
            }
            for (change, location) in batch.changes.into_iter().zip(locations) {
                match change {
                    Change::Put { stored } => {
                        validate_doc(&stored.document)
                            .map_err(|e| Error::Corrupt(e.to_string()))?;
                        if stored.version != seq {
                            return Err(Error::Corrupt("WAL document version".into()));
                        }
                        remember_delta_key(&mut shadow, &stored.document.key);
                        let filter = light::LightFilter::new(&stored.document);
                        light.insert(
                            Arc::new(stored.document.key),
                            light::LightRow {
                                wal: crate::wal_delta::Row {
                                    version: seq,
                                    location: location
                                        .ok_or_else(|| Error::Corrupt("WAL location".into()))?,
                                },
                                filter,
                            },
                        );
                    }
                    Change::Delete { key } => {
                        validate_key(&key).map_err(|e| Error::Corrupt(e.to_string()))?;
                        remember_delta_key(&mut shadow, &key);
                        light.remove(&key);
                    }
                }
            }
            Ok(())
        })?;
        let mut count = 0;
        // Building the masks reads keys of the runs (at least each first key).
        // A sealed open has not checked every MET04 page, so damage found here
        // reopens every run strictly, which checks and rebuilds derived files.
        // A strict open reads the keys and trusts no masks kept on disk.
        let saved = (sealed && !legacy).then(|| saved_masks::load(&dir, &runs));
        let saved = saved.flatten();
        let mut saved_masks = Vec::new();
        if saved
            .as_ref()
            .is_some_and(|masks| masks.len() == runs.len())
        {
            saved_masks.extend(runs.iter().map(|run| run.source.clone()));
        }
        let built = match saved {
            Some(masks) => open_masks::build_after(&runs, &shadow, masks),
            None => open_masks::build(&runs, &shadow),
        };
        let (mask_cache, run_documents) = match built {
            Err(Error::Corrupt(_)) if sealed && !legacy => {
                let sources = runs.iter().map(|run| run.source.clone()).collect();
                drop(std::mem::take(&mut runs));
                runs = load_strict_runs(&dir, sources)?;
                saved_masks.clear();
                open_masks::build(&runs, &shadow)?
            }
            built => built?,
        };
        {
            count += run_documents;
        }
        let delta_bytes = light
            .values()
            .map(|r| r.location.len as usize)
            .sum::<usize>();
        count += light.len();
        let sorted_fields: Arc<[String]> = std::mem::take(&mut options.sorted_fields).into();
        let revision_reclamation = options.revision_reclamation;
        let large_merges = merge_all::Automatic::new(options.large_merges);
        let streamed_wal_layer = options.streamed_wal_layer;
        let derived_disabled = !options.derived_indexes;
        let mut db = Self {
            dir,
            _lock: lock,
            log,
            active,
            generation,
            next_id,
            sequence,
            count,
            runs,
            retired: Vec::new(),
            shadow,
            delta_bytes,
            options,
            job: None,
            small_job: None,
            merge_all: None,
            large_merges,
            large_merge: LARGE_MERGE,
            part_rows: streamed::part_rows(),
            // The measured prototype retains its disk win, but its read-p95
            // acceptance gate is still open. Explicit opt-in until resolved.
            background_revision: background_revision::State::default(),
            revision_reclamation,
            revision_responsive: true,
            maintenance_activity: Arc::default(),
            poisoned: false,
            background_error: None,
            mask_cache: std::sync::Mutex::new(mask_cache),
            saved_masks: Some(saved_masks),
            snapshot_context: None,
            light,
            streamed_wal_layer,
            light_flush: None,
            write_profile: None,
            syncers: Default::default(),
            helpers: Default::default(),
            derived: derived::State {
                disabled: derived_disabled,
                ..Default::default()
            },
            integrity: Default::default(),
            damaged_runs: BTreeSet::new(),
            sorted_fields,
            large_documents,
        };
        db.queue_scrub();
        crate::reclaim::collect_open_temporaries(&db.dir, &BTreeSet::new())?;
        // Recovery can flush a full delta and spawn a new merge worker. Scratch
        // scavenging must finish BEFORE that worker can create live build files.
        if db.needs_flush() {
            db.flush()?;
        }
        // A sealed open has not verified every source, so it removes no old
        // generation; the next publication or a strict open reclaims them.
        if !sealed {
            db.try_reclaim();
        }
        Ok(db)
    }
    fn ensure_run(&self, run: &Run) -> Result<()> {
        run.index.authorize_text_covering();
        Ok(())
    }
    fn ensure_sources(&self) -> Result<()> {
        for run in &self.runs {
            self.ensure_run(run)?;
        }
        Ok(())
    }
    /// Explicitly prepare disposable VFY01 index block checks after full integrity verification.
    /// No source/index payloads or publication markers are changed.
    pub(crate) fn prepare_open_checks(&self) -> Result<()> {
        self.check_integrity()?;
        for run in &self.runs {
            run.index
                .prepare_open_checks(&run.source.path(&self.dir, "idx"))?;
        }
        Ok(())
    }
    /// Rewrites every run's index cache in an older layout, consuming this
    /// handle before callers reopen it. A test tool: it produces the layouts
    /// that older databases hold, so their read paths stay tested. Writers
    /// emit SEG06 with source references.
    pub(crate) fn repack_index_cache(self, layout: crate::IndexCacheLayout) -> Result<()> {
        self.healthy()?;
        if self.job.is_some()
            || self.small_job.is_some()
            || !self.shadow.is_empty()
            || self.runs.iter().any(|r| r.source.kind != Kind::Run)
        {
            return Err(Error::Invalid(
                "repack requires idle native immutable runs".into(),
            ));
        }
        self.ensure_sources()?;
        for run in &self.runs {
            run.index
                .repack(&run.source.path(&self.dir, "idx"), layout)?;
        }
        Ok(())
    }
    /// Explicit full integrity pass, including sources verified earlier this session.
    /// Corrupt/missing derived indexes may be rebuilt; source bytes are never repaired.
    pub fn check_integrity(&self) -> Result<()> {
        self.check_runs(false)
    }
    /// Reads every run and the log whole. With `seal`, as maintenance does it:
    /// only runs without a seal, which get one from the handle this check has
    /// just opened strictly. A seal says that its run was read whole once, and
    /// a run never changes. Runs that a merge found damaged are read again, so
    /// that maintenance goes on reporting them.
    fn check_runs(&self, seal: bool) -> Result<()> {
        self.healthy()?;
        let verified = |source: &Source| {
            seal && source.kind == Kind::Run
                && !self.damaged_runs.contains(&source.id)
                && (source.path(&self.dir, crate::segment::seal::SUFFIX)).exists()
        };
        let sources: Vec<Source> = (self.runs.iter())
            .map(|run| run.source.clone())
            .filter(|source| !verified(source))
            .collect();
        // Runs side by side, on no more threads than an idle machine spares.
        // The first damage in run order is reported.
        let spare = std::thread::available_parallelism().map_or(1, usize::from) - 1;
        let check = |source: &Source| -> Result<()> {
            let verified = open_source(&self.dir, source.clone(), false)?;
            if seal && verified.source.kind == Kind::Run {
                let path = verified
                    .source
                    .path(&self.dir, crate::segment::seal::SUFFIX);
                // Best effort: a missing seal only means a strict next open.
                if !path.exists()
                    && verified
                        .index
                        .prepare_open_checks(&verified.source.path(&self.dir, "idx"))
                        .is_ok()
                {
                    let _ = verified.index.write_seal(&path);
                }
            }
            Ok(())
        };
        ahead::shared(&sources, spare.min(CHECK_HELPERS), check).collect::<Result<()>>()?;
        let mut log = self.log.try_clone()?;
        let sequence = format::check_log(&mut log, self.active.end, |seq, batch| {
            for change in batch.changes {
                match change {
                    Change::Put { stored } => {
                        validate_doc(&stored.document)
                            .map_err(|e| Error::Corrupt(e.to_string()))?;
                        if stored.version == 0 || stored.version > seq {
                            return Err(Error::Corrupt("invalid WAL version".into()));
                        }
                    }
                    Change::Delete { key } => {
                        validate_key(&key).map_err(|e| Error::Corrupt(e.to_string()))?
                    }
                }
            }
            Ok(())
        })?;
        if sequence != self.sequence {
            return Err(Error::Corrupt("WAL sequence mismatch".into()));
        }
        Ok(())
    }
    fn healthy(&self) -> Result<()> {
        if self.poisoned {
            Err(Error::Poisoned)
        } else {
            Ok(())
        }
    }
    fn allocate(&mut self) -> Result<u64> {
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("generation overflow".into()))?;
        Ok(id)
    }
    fn version(&self, key: &Key) -> Result<Option<u64>> {
        if let Some(row) = self.light.get(key) {
            return Ok(Some(row.version));
        }
        if self.shadow.contains(key) {
            return Ok(None);
        }
        for run in self.runs.iter().rev() {
            self.ensure_run(run)?;
            if run.index.contains_key(key)? {
                return run.index.version(key);
            }
        }
        Ok(None)
    }
    pub fn get(&self, key: &Key) -> Result<Option<StoredDocument>> {
        let _reader = self.maintenance_activity.read();
        self.healthy()?;
        validate_key(key)?;
        if let Some(row) = self.light.get(key) {
            return row.read(&self.log, key).map(Some);
        }
        if self.shadow.contains(key) {
            return Ok(None);
        }
        for run in self.runs.iter().rev() {
            self.ensure_run(run)?;
            if run.index.contains_key(key)? {
                return run.index.get(key);
            }
        }
        Ok(None)
    }
    /// A document's fields without its title and text: a large document is
    /// read in pieces and its text is not kept.
    pub fn get_fields(
        &self,
        key: &Key,
    ) -> Result<Option<std::collections::BTreeMap<String, serde_json::Value>>> {
        let _reader = self.maintenance_activity.read();
        self.healthy()?;
        validate_key(key)?;
        if let Some(row) = self.light.get(key) {
            // WAL-layer rows are small commits (8 MiB at most).
            return row.read(&self.log, key).map(|s| Some(s.document.fields));
        }
        if self.shadow.contains(key) {
            return Ok(None);
        }
        for run in self.runs.iter().rev() {
            self.ensure_run(run)?;
            if run.index.contains_key(key)? {
                return run.index.get_fields(key);
            }
        }
        Ok(None)
    }
    fn needs_flush(&self) -> bool {
        self.shadow.len() >= self.options.max_delta_keys
            || self.delta_bytes >= self.options.max_delta_bytes
    }
    /// Commit `mutations` atomically: one sequence, all or nothing. Takes a
    /// `Vec<Mutation>` or any iterator of `Mutation` or `Result<Mutation>`;
    /// an `Err` item aborts the commit before anything is written.
    ///
    /// The mutations stream into a staging file: 1..10,000 mutations,
    /// documents up to `MAX_DOCUMENT_BYTES` encoded, a 64 MiB frame, and
    /// key/builder allowances that can reject a batch before the frame limit.
    /// The commit publishes a run (or, with the WAL layer, a WAL frame).
    pub fn commit<I>(&mut self, mutations: I) -> Result<u64>
    where
        I: IntoIterator,
        I::Item: crate::IntoMutation,
    {
        use crate::IntoMutation;
        self.commit_streamed(mutations.into_iter().map(IntoMutation::into_mutation))
    }
    /// `commit` for puts whose title and text are borrowed: they are
    /// written to the stage straight from the caller's buffers, so a large
    /// document costs no owned copy (a C ABI caller's packet, say).
    pub fn commit_borrowed<'a, I>(&mut self, mutations: I) -> Result<u64>
    where
        I: IntoIterator<Item = Result<crate::MutationRef<'a>>>,
    {
        self.commit_streamed(mutations)
    }
    /// One page hit: the whole document, or with `Hits::Keys` only its key
    /// and version, from the index record of a run or from the delta, so
    /// no document is read for the page.
    pub(crate) fn hit_at(
        &self,
        hits: crate::Hits,
        key: &Key,
        run: Option<(usize, u32)>,
    ) -> Result<crate::Hit> {
        let missing = || Error::Corrupt("missing search hit".into());
        Ok(match (hits, run) {
            (crate::Hits::Full, Some((n, id))) => {
                self.runs[n].index.read_selected_document(id)?.into()
            }
            (crate::Hits::Full, None) => self.get(key)?.ok_or_else(missing)?.into(),
            (crate::Hits::Keys, Some((n, id))) => crate::Hit {
                key: key.clone(),
                version: self.runs[n].index.record_version(id)?,
                document: None,
            },
            (crate::Hits::Keys, None) => crate::Hit {
                key: key.clone(),
                version: self.version(key)?.ok_or_else(missing)?,
                document: None,
            },
        })
    }
    /// One page of `query`: matches in `query.sort` order, counted as
    /// `query.count` asks. The engine chooses the execution path; every path
    /// returns the same page.
    pub fn search(&self, query: &Query) -> Result<Page> {
        self.search_routed(query, None)
    }

    /// Key order, exact count, any offset: the one exact path of `search`
    /// and `search_cancellable`. With a token, it stops at cancellation
    /// within 256 candidates of a run's scan and between page reads.
    pub(crate) fn search_exact(&self, query: &Query, token: Option<&CancelToken>) -> Result<Page> {
        self.grouped_slots_page(query, token)
    }

    /// Run/slot hydration with identical query semantics.
    pub(crate) fn direct_slots_page(
        &self,
        query: &Query,
        token: Option<&CancelToken>,
    ) -> Result<Page> {
        self.search_impl(query, 1, token)
    }

    /// Bounded, grouped payload reads from visible run/slot selections.
    pub(crate) fn grouped_slots_page(
        &self,
        query: &Query,
        token: Option<&CancelToken>,
    ) -> Result<Page> {
        // Keep the measured deep-offset regression out of the grouped path.
        // Ranked cursors will replace the full-ID fallback in a later stage.
        if query
            .offset
            .checked_add(query.limit)
            .is_some_and(|n| n <= 4096)
        {
            self.search_impl(query, 2, token)
        } else {
            self.direct_slots_page(query, token)
        }
    }

    fn search_impl(
        &self,
        query: &Query,
        hydration: u8,
        token: Option<&CancelToken>,
    ) -> Result<Page> {
        if Self::captures_checked_page(query, hydration) {
            return self.search_impl_mode::<true>(query, hydration, token);
        }
        self.search_impl_mode::<false>(query, hydration, token)
    }

    fn captures_checked_page(query: &Query, hydration: u8) -> bool {
        query.offset == 0
            && query.limit <= 50
            && hydration == 2
            && query.text.len() <= 4096
            && query
                .text
                .split_whitespace()
                .any(|term| term.chars().nth(3).is_some())
    }

    fn search_impl_mode<const CAPTURE: bool>(
        &self,
        query: &Query,
        hydration: u8,
        token: Option<&CancelToken>,
    ) -> Result<Page> {
        crate::cancel::check(token)?;
        let _reader = self.maintenance_activity.read();
        self.healthy()?;
        self.ensure_sources()?;
        validate_key(&Key::new(
            &query.scope,
            query.collection.as_deref().unwrap_or("_"),
            "_",
        ))?;
        if query.limit == 0
            || query.limit > 1000
            || query.text.len() > 4096
            || query.exact.len() > 256
            || query.ranges.len() > 32
        {
            return Err(Error::Invalid("query limits exceeded".into()));
        }
        if query.exact.values().any(|v| v.is_array() || v.is_object())
            || query.ranges.iter().any(|r| r.min > r.max)
        {
            return Err(Error::Invalid("invalid query filters".into()));
        }
        if let Some(k) = &query.linked_to {
            validate_key(k)?;
            if k.scope != query.scope {
                return Err(Error::Invalid("linked_to scope mismatch".into()));
            }
        }
        let delta = self.delta_matches(query)?;
        let mut lists = vec![];
        let mut total = delta.len();
        // Keep ordinary numbered pages bounded. Very large offsets retain the
        // original path until ranked disk cursors replace that fallback.
        let prefix_limit = query.offset.checked_add(query.limit).filter(|n| *n <= 4096);
        let mut checked_page = crate::segment::CheckedPage::new(query.limit);
        let reuse_checked = CAPTURE;
        let mut fallback_positions = Vec::new();
        for (n, run) in self.runs.iter().enumerate() {
            crate::cancel::check(token)?;
            let mask = self.first_mask(n)?;
            let hidden = |id: u32| mask[id as usize / 64] & (1u64 << (id % 64)) != 0;
            let ids = if let Some(limit) = prefix_limit {
                let (count, ids) = if reuse_checked {
                    run.index.prefix_matches_checked(
                        query,
                        &mask,
                        limit,
                        n,
                        &mut checked_page,
                        token,
                    )?
                } else {
                    run.index.prefix_matches(query, &mask, limit, token)?
                };
                total += count;
                ids
            } else {
                let ids = run
                    .index
                    .matches(query, crate::segment::hide_after_cancel(token, hidden))?;
                crate::cancel::check(token)?;
                total += ids.len();
                ids
            };
            lists.push(ids);
        }
        let mut heap: BinaryHeap<Reverse<(Key, usize, usize)>> = BinaryHeap::new();
        for (n, ids) in lists.iter().enumerate() {
            if let Some(id) = ids.first() {
                heap.push(Reverse((self.runs[n].index.key(*id)?, n, 0)));
            }
        }
        if let Some(key) = delta.first() {
            heap.push(Reverse((key.as_ref().clone(), self.runs.len(), 0)));
        }
        let mut hits = vec![];
        // `Hits::Keys`: key and version from the index, nothing hydrated.
        let keys_only = query.hits == crate::Hits::Keys;
        let mut key_hits = Vec::new();
        let mut selected = Vec::new();
        let grouped = hydration == 2 && !keys_only;
        let mut reused = if CAPTURE {
            // The exact total is already known. Keep the page buffer bounded
            // without geometric growth surviving the final in-place collect.
            Vec::with_capacity(query.limit.min(total))
        } else {
            Vec::new()
        };
        let mut page_size = 0;
        let mut position = 0;
        let mut steps = 0usize;
        while let Some(Reverse((key, n, slot))) = heap.pop() {
            steps += 1;
            if steps.is_multiple_of(64) {
                crate::cancel::check(token)?;
            }
            if position < query.offset {
                // Lists are already sorted and visibility-resolved. Skip the
                // range preceding the next competing run in logarithmic reads.
                let available = if n == self.runs.len() {
                    delta.len()
                } else {
                    lists[n].len()
                };
                let end = available.min(slot.saturating_add(query.offset - position));
                let next_key = |index: usize| -> Result<Key> {
                    if n == self.runs.len() {
                        Ok(delta[index].as_ref().clone())
                    } else {
                        self.runs[n].index.key(lists[n][index])
                    }
                };
                let mut lo = slot;
                let mut hi = end;
                if let Some(Reverse((boundary, _, _))) = heap.peek() {
                    while lo < hi {
                        let mid = lo + (hi - lo) / 2;
                        if next_key(mid)? < *boundary {
                            lo = mid + 1;
                        } else {
                            hi = mid;
                        }
                    }
                } else {
                    lo = end;
                }
                if lo > slot {
                    position += lo - slot;
                    if lo < available {
                        heap.push(Reverse((next_key(lo)?, n, lo)));
                    }
                    continue;
                }
            }

            if position >= query.offset {
                if grouped {
                    let retained = if reuse_checked && n < self.runs.len() {
                        checked_page.take(&key, n, lists[n][slot])?
                    } else {
                        None
                    };
                    if let Some(stored) = retained {
                        reused.push((page_size, stored));
                    } else {
                        selected.push((n, slot));
                        if CAPTURE {
                            fallback_positions.push(page_size);
                        }
                    }
                }
                if !grouped && !keys_only {
                    // Visibility was resolved while producing each run's ID list.
                    // The opt-in experiment keeps that run/slot for hydration.
                    let by_key = || {
                        self.get(&key)?
                            .ok_or_else(|| Error::Corrupt("missing search hit".into()))
                    };
                    let hit = if hydration == 1 {
                        if n == self.runs.len() {
                            self.get(&key)?
                                .ok_or_else(|| Error::Corrupt("missing delta search hit".into()))?
                        } else {
                            self.runs[n].index.read_selected_document(lists[n][slot])?
                        }
                    } else {
                        by_key()?
                    };
                    hits.push(hit);
                }
                if keys_only {
                    let run = (n < self.runs.len()).then(|| (n, lists[n][slot]));
                    key_hits.push(self.hit_at(crate::Hits::Keys, &key, run)?);
                }
                page_size += 1;
                if page_size == query.limit {
                    break;
                }
            }
            position += 1;
            let next = slot + 1;
            let key = if n == self.runs.len() {
                delta.get(next).map(|key| key.as_ref().clone())
            } else {
                lists[n]
                    .get(next)
                    .map(|id| self.runs[n].index.key(*id))
                    .transpose()?
            };
            if let Some(key) = key {
                heap.push(Reverse((key, n, next)));
            }
        }
        // Any remaining copies are outside the selected page (e.g. displaced
        // by delta hits). Release them before allocating fallback documents.
        drop(checked_page);
        if grouped {
            let mut by_run: BTreeMap<usize, Vec<(u32, usize)>> = BTreeMap::new();
            let mut hydrated = if CAPTURE {
                reused
            } else {
                Vec::with_capacity(selected.len())
            };
            if CAPTURE {
                hydrated.reserve_exact(selected.len());
            }
            for (ordinal, (run, slot)) in selected.into_iter().enumerate() {
                let position = if CAPTURE {
                    fallback_positions[ordinal]
                } else {
                    ordinal
                };
                if run == self.runs.len() {
                    let key = &delta[slot];
                    let stored = self
                        .get(key)?
                        .ok_or_else(|| Error::Corrupt("missing delta search hit".into()))?;
                    hydrated.push((position, stored));
                } else {
                    by_run
                        .entry(run)
                        .or_default()
                        .push((lists[run][slot], position));
                }
            }
            // One bounded window is reused across all selected runs.
            let mut scratch = Vec::new();
            for (run, slots) in by_run {
                crate::cancel::check(token)?;
                self.runs[run]
                    .index
                    .read_selected_batch(&slots, &mut scratch, &mut hydrated)?;
            }
            hydrated.sort_unstable_by_key(|(position, _)| *position);
            hits = hydrated.into_iter().map(|(_, stored)| stored).collect();
        }
        if query.hits == crate::Hits::Keys {
            return Ok(Page::exact(total, self.sequence, key_hits));
        }
        Ok(Page::exact(
            total,
            self.sequence,
            hits.into_iter().map(crate::Hit::from).collect(),
        ))
    }

    fn descriptors(&self) -> Vec<Source> {
        self.runs.iter().map(|r| r.source.clone()).collect()
    }
    /// Reclaim obsolete engine-owned files after full integrity validation.
    /// Current sources/WAL, pinned readers, and in-flight merge files survive.
    /// An I/O error can leave a partially completed, safely retryable cleanup.
    pub(crate) fn reclaim_obsolete(&mut self) -> Result<crate::ReclaimStats> {
        self.check_integrity()?;
        self.syncers.closed();
        self.collect_obsolete()
    }

    fn collect_obsolete(&mut self) -> Result<crate::ReclaimStats> {
        self.removal()?
            .map_or(Ok(Default::default()), |removal| removal.run())
    }

    /// `collect_obsolete`; a file in use is left to the maintenance steps.
    fn collect_unused(&mut self) -> Result<()> {
        match self.collect_obsolete() {
            Err(e) if crate::reclaim::in_use(&e) => {
                self.background_revision.collect = true;
                Ok(())
            }
            other => other.map(drop),
        }
    }

    /// What can be removed now, checked against the latest publication.
    fn removal(&mut self) -> Result<Option<crate::reclaim::Removal>> {
        self.healthy()?;
        if manifest::inventory(&self.dir)?.0 != Some(self.generation) {
            return Err(Error::Corrupt("reclaim latest publication changed".into()));
        }
        // Re-read the authoritative root. A corrupt/stale manifest must never
        // turn the in-memory descriptor list into authority for deletion. The
        // snapshot collector compares these same bytes, read once.
        let root = manifest::read_bytes(&self.dir, self.generation)?;
        match manifest::parse(&root, self.generation)? {
            Publication::Current(m) if m.active == self.active && m.runs == self.descriptors() => {}
            Publication::Legacy { end }
                if self.active.id == self.generation
                    && self.active.end == end
                    && self.runs.len() == 1
                    && self.runs[0].source.kind == Kind::Legacy
                    && self.runs[0].source.id == self.generation
                    && self.runs[0].source.end == end => {}
            _ => {
                return Err(Error::Corrupt(
                    "reclaim publication identity mismatch".into(),
                ));
            }
        }
        let mut live: BTreeSet<_> = self
            .runs
            .iter()
            .map(|r| (r.source.kind, r.source.id))
            .collect();
        live.insert((Kind::Legacy, self.active.id));
        self.light_flush_live(&mut live);
        self.retired
            .retain(|(_, reader)| reader.strong_count() != 0);
        for job in self.jobs() {
            live.insert((Kind::Run, job.output_id));
            live.extend(job.inputs.iter().map(|source| (source.kind, source.id)));
        }
        self.background_revision.protect(&mut live);
        if let Some(context) = &self.snapshot_context {
            return context
                .gc
                .writer_removal(self.generation, root, live, self.retired.clone());
        }
        live.extend(self.retired.iter().map(|(s, _)| (s.kind, s.id)));
        Ok(Some(crate::reclaim::Removal {
            dir: self.dir.clone(),
            generation: self.generation,
            live,
            turn: self.syncers.turn.clone(),
        }))
    }

    fn try_reclaim(&mut self) {
        // Publication already succeeded: cleanup failure must not turn an
        // acknowledged write into an ambiguous error or poison the database.
        // Explicit reclaim reports errors; later publication/open retries.
        // On Windows removing files took up to 0.34 s of a commit: there a
        // kept thread does it, and nothing waits for it. Elsewhere only the
        // files of a run of `merge_all` take long.
        let gone = (self.retired.iter())
            .filter(|(_, reader)| reader.strong_count() == 0)
            .map(|(source, _)| source.end);
        let beside = gone.sum::<u64>() > LARGE_MERGE.bytes;
        let Ok(Some(removal)) = self.removal() else {
            return;
        };
        self.syncers.remove(removal, beside);
    }
    /// Publish manifest version 4 before the first document above
    /// `LEGACY_DOCUMENT_BYTES` reaches the WAL, so earlier releases refuse
    /// the database at open instead of failing on the reads that reach it.
    pub(crate) fn mark_large_documents(&mut self) -> Result<()> {
        if self.large_documents {
            return Ok(());
        }
        self.large_documents = true;
        let id = self.allocate()?;
        let manifest = Manifest {
            version: manifest::LARGE_DOCUMENTS_VERSION,
            runs: self.descriptors(),
            active: self.active.clone(),
        };
        if let Err(e) = self.publish(id, &manifest) {
            self.large_documents = false;
            return Err(e);
        }
        self.refresh_snapshots()
    }
    fn publish(&mut self, id: u64, m: &Manifest) -> Result<()> {
        let _phase = profile::phase(
            self.write_profile.is_some(),
            "manifest.publish",
            self.sequence,
            self.active.id,
        );
        // Once large, always large: version 4 survives later publications.
        let marked;
        let m = if self.large_documents && m.version != manifest::LARGE_DOCUMENTS_VERSION {
            marked = Manifest {
                version: manifest::LARGE_DOCUMENTS_VERSION,
                ..m.clone()
            };
            &marked
        } else {
            m
        };
        let context = self.snapshot_context.clone();
        let _snapshot_gc = context.as_ref().map(|c| c.gc.writer_guard()).transpose()?;
        // Nothing is published yet: the handle stays usable after an error.
        manifest::prepare(&self.dir, id, m)?;
        if let Err(e) = manifest::commit(&self.dir, id) {
            self.poisoned = true;
            return Err(e);
        }
        self.generation = id;
        Ok(())
    }
    /// Removes the files of IDs that a failed write or merge allocated and
    /// never published, so that retries on a full disk do not use up what is
    /// left of it. Kept when the publication itself is in doubt. Best effort:
    /// what stays is collected after a later publication, as after a crash.
    fn discard_unpublished(&self, ids: std::ops::Range<u64>) {
        if self.poisoned || ids.contains(&self.generation) {
            return;
        }
        self.remove_files_of(|id| ids.contains(&id));
    }
    /// The same for runs a commit wrote and merged before publishing any.
    fn discard_sources(&self, sources: &[Source]) {
        self.remove_files_of(|id| sources.iter().any(|s| s.id == id));
    }
    fn remove_files_of(&self, ids: impl Fn(u64) -> bool) {
        // Windows does not remove a file whose source handle is still open.
        self.syncers.closed();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let unpublished = (name.to_str().and_then(crate::reclaim::owned))
                .is_some_and(|(_, id, suffix)| ids(id) && suffix != "ready");
            if unpublished {
                let _ = crate::durable::remove(&entry.path());
            }
        }
    }
    /// Write only the resident delta and retain all prior immutable sources.
    pub fn flush(&mut self) -> Result<Stats> {
        self.flush_with(true)
    }
    /// `flush`; with `reclaim_unchanged` false an empty delta skips the
    /// cleanup pass, for a caller that runs one after its own publication.
    /// The pass reads the directory and the publication root again, which
    /// is slow on Windows.
    pub(crate) fn flush_with(&mut self, reclaim_unchanged: bool) -> Result<Stats> {
        let _writer = crate::access::WriterScope::enter();
        match self.light_flush_ready(true) {
            // The same rows are flushed right here instead.
            Err(Error::Io(_)) if !self.poisoned => {}
            other => drop(other?),
        }
        self.healthy()?;
        self.ensure_sources()?;
        self.poll_compaction()?;
        if self.shadow.is_empty() {
            if reclaim_unchanged {
                self.try_reclaim();
            }
            return self.stats();
        }
        let mut index = Index::default();
        if !self.derived.disabled {
            index.words = Some(crate::index::Words::inline(&self.dir));
        }
        let mut mtimes = Vec::with_capacity(self.shadow.len());
        for key in &self.shadow {
            let stored = self.get(key)?;
            mtimes.push(
                stored
                    .as_ref()
                    .map(|s| crate::segment::order::document_mtime(&s.document.fields)),
            );
            if let Some(stored) = stored {
                index.add_builder(&stored)?;
            }
        }
        let order = self
            .writer_order()
            .then(|| crate::segment::order::OrderIndex::from_slots(mtimes));
        let words = index
            .words
            .take()
            .map(crate::index::Words::finish)
            .transpose()?;
        let first = self.next_id;
        let result = self.publish_delta(&index, words, order);
        if result.is_err() {
            self.discard_unpublished(first..self.next_id);
        }
        result?;
        self.refresh_snapshots()?;
        self.try_reclaim();
        if self.runs.len() >= 4 {
            self.start_compaction_mode(true)?;
        }
        self.stats()
    }
    /// Writes the delta as a run and publishes it with a new active log.
    fn publish_delta(
        &mut self,
        index: &Index,
        words: Option<crate::segment::words_build::WordPairs>,
        order: Option<crate::segment::order::OrderIndex>,
    ) -> Result<()> {
        let id = self.allocate()?;
        let changes = self.shadow.iter().map(|key| {
            Ok(match self.get(key)? {
                Some(stored) => Change::Put { stored },
                None => Change::Delete {
                    key: own_delta_key(key),
                },
            })
        });
        let records = self
            .shadow
            .iter()
            .enumerate()
            .map(|(slot, key)| {
                let id = u32::try_from(slot)
                    .map_err(|_| Error::Invalid("delta checkpoint exceeds u32".into()))?;
                Ok((own_delta_key(key), id))
            })
            .collect::<Result<std::collections::BTreeMap<_, _>>>()?;
        let run = write_commit_run(
            &self.dir,
            id,
            self.sequence,
            changes,
            index,
            words,
            &records,
            order,
        )?;
        let id = self.allocate()?;
        let (log, active) = self.new_active_wal(id, self.sequence)?;
        let mut runs = self.descriptors();
        runs.push(run.source.clone());
        self.publish(
            id,
            &Manifest {
                version: 3,
                runs,
                active: active.clone(),
            },
        )?;
        self.log = log;
        self.active = active;
        self.runs.push(run);
        self.light.clear();
        self.shadow.clear();
        self.delta_bytes = 0;
        Ok(())
    }
    /// Flush, then schedule at most one bounded merge; does not wait for it.
    pub(crate) fn compact(&mut self) -> Result<Stats> {
        self.flush()?;
        self.start_compaction()?;
        self.stats()
    }

    pub(crate) fn start_compaction(&mut self) -> Result<bool> {
        self.start_compaction_mode(false)
    }
    fn start_compaction_mode(&mut self, automatic: bool) -> Result<bool> {
        // After a failed merge the usual ones go first.
        if automatic
            && self.background_error.is_none()
            && (self.request_large_merge() || self.merge_all.is_some())
        {
            if self.advance_merge_all()? {
                return Ok(true);
            }
            if self.merge_all_waits() {
                return Ok(false);
            }
        }
        if self.start_normal_compaction(automatic)? {
            return Ok(true);
        }
        if !self.revision_reclamation {
            return Ok(false);
        }
        if self.revision_responsive {
            return if automatic {
                Ok(false) // The live write path or idle poll schedules revision work.
            } else {
                self.schedule_background_revision()
            };
        }
        let progressing = self.streamed_wal_layer;
        if automatic && !progressing {
            return Ok(false);
        }
        self.start_revision_reclamation()
    }
    /// The running merges, or revisions started as one.
    fn jobs(&self) -> impl Iterator<Item = &Job> {
        self.job.iter().chain(&self.small_job)
    }
    /// Runs no new merge can take.
    fn unmergeable(&self) -> BTreeSet<u64> {
        let mut blocked = self.damaged_runs.clone();
        blocked.extend(self.jobs().flat_map(|j| &j.inputs).map(|s| s.id));
        blocked
    }
    fn normal_compaction_range(&self, automatic: bool) -> Option<(usize, usize)> {
        select_merge(
            &self.descriptors(),
            automatic,
            &self.unmergeable(),
            self.large_merge,
        )
    }
    /// Merge small runs beside a running merge or revision, of runs those do
    /// not replace. Commits would otherwise pile up behind it and wait.
    /// `waiting`: a commit does wait, so any runs that fit will do.
    fn start_small_merge(&mut self, waiting: bool) -> Result<bool> {
        self.healthy()?;
        self.ensure_sources()?;
        if self.small_job.is_some() || (self.job.is_none() && !self.background_revision.pending()) {
            return Ok(false);
        }
        let mut blocked = self.unmergeable();
        blocked.extend(self.background_revision.inputs().iter().map(|s| s.id));
        // A step of `merge_all` can take minutes, and new commits then need
        // every usual merge beside it.
        let size = if self.job.as_ref().is_some_and(|job| job.stop.is_some()) {
            self.large_merge
        } else {
            MergeSize {
                keys: SMALL_MERGE.keys.min(self.large_merge.keys),
                bytes: SMALL_MERGE.bytes.min(self.large_merge.bytes),
            }
        };
        let runs = self.descriptors();
        let range = if waiting {
            select_group(&runs, true, true, &blocked, size)
        } else {
            select_merge(&runs, true, &blocked, size)
        };
        let Some(range) = range else {
            return Ok(false);
        };
        self.small_job = Some(self.spawn_merge(range, Lane::Small)?);
        Ok(true)
    }

    fn start_normal_compaction(&mut self, automatic: bool) -> Result<bool> {
        self.healthy()?;
        self.ensure_sources()?;
        if automatic && self.start_small_merge(false)? {
            return Ok(true);
        }
        if self.job.is_some() {
            return Ok(false);
        }
        let Some(range) = self.normal_compaction_range(automatic) else {
            return Ok(false);
        };
        self.job = Some(self.spawn_merge(range, Lane::Large)?);
        Ok(true)
    }
    fn spawn_merge(&mut self, (start, end): (usize, usize), lane: Lane) -> Result<Job> {
        self.spawn_merge_of(self.runs[start..end].to_vec(), lane, None)
    }
    fn spawn_merge_of(
        &mut self,
        inputs: Vec<Run>,
        lane: Lane,
        whole: Option<merge_all::Whole>,
    ) -> Result<Job> {
        let shared = payload_dict::shared(&self.runs);
        let descriptors = inputs.iter().map(|r| r.source.clone()).collect();
        let dir = self.dir.clone();
        let id = self.allocate()?;
        let dictionary = !self.derived.disabled;
        let mtime_order = dictionary && self.sorted_fields.iter().any(|f| f == "mtime");
        let stop = whole.as_ref().map(|whole| whole.stop.clone());
        let control = stop.clone();
        let work = move || {
            let inputs: Vec<Run> = inputs;
            let _scope = maintenance::Scope::enter(control.clone());
            enter_lane(lane);
            #[cfg(test)]
            if matches!(lane, Lane::Large | Lane::Whole) {
                test_jobs::wait(&dir);
            }
            let _writer = crate::access::WriterScope::enter();
            let sequence = inputs.last().unwrap().source.sequence;
            let left_out = merge_all::LeftOut::new(&inputs, whole.as_ref())?;
            let _pace = whole.as_ref().map(|_| merge_all::Pace::start(&dir, id));
            drop(whole);
            let mut slots = 0u64;
            let mut origins = Origins::new(&inputs);
            let maps = {
                for run in &inputs {
                    let mut file = File::open(run.source.path(&dir, "fdb"))?;
                    let actual = file.metadata()?.len();
                    if actual < run.source.end
                        || (run.source.kind == Kind::Run && actual != run.source.end)
                        || format::prefix_crc(&mut file, run.source.end)? != run.source.checksum
                    {
                        return Err(Error::Corrupt("merge source checksum mismatch".into()));
                    }
                    run.index.verify_reuse()?;
                }
                let mut maps: Vec<_> = inputs
                    .iter()
                    .map(|run| vec![u32::MAX; run.index.len()])
                    .collect();
                for (output, item) in left_out.keys(&inputs)?.enumerate() {
                    let (n, slot) = item?;
                    let output = u32::try_from(output)
                        .ok()
                        .filter(|id| *id != u32::MAX)
                        .ok_or_else(|| Error::Invalid("merge ID capacity".into()))?;
                    if !inputs[n].index.deleted(slot) {
                        maps[n][slot as usize] = output;
                    }
                    origins.keep(n, slot);
                    slots = u64::from(output) + 1;
                }
                maps
            };
            if slots == 0 {
                return Ok(JobOutput::Retire);
            }
            std::thread::scope(|scope| {
                // The dictionary and its gram lists need only the maps: they are
                // written while the payloads are copied and the index is built.
                let words = dictionary.then(|| {
                    let (dir, inputs, maps, control) = (&dir, &inputs, &maps, control.clone());
                    std::thread::Builder::new()
                        .name("fdb-merge-words".into())
                        .spawn_scoped(scope, move || {
                            let _scope = maintenance::Scope::enter(control);
                            enter_lane(lane);
                            prepare_merged_words(dir, id, inputs, maps, slots)
                        })
                });
                // Live payloads are copied as stored (CRC-checked against their
                // records), recoded only for the new run's dictionary. The new
                // run's records come from the copies, so its source is not read
                // back: offset, and length and CRC of the bytes written (a large
                // payload copied in pieces keeps its record's).
                let dict = payload_dict::for_output(&inputs, shared)?;
                let mut offsets = Vec::new();
                let changes = left_out.keys(&inputs)?.map(|item| {
                    let (n, slot) = item?;
                    format::Copied::of(&inputs[n].index, slot, dict.as_deref())
                });
                let source = write_source(
                    &dir,
                    id,
                    sequence,
                    dict.as_deref(),
                    changes,
                    |offset, entry, payload| {
                        if entry.is_put() {
                            let written = (!payload.is_empty())
                                .then(|| (payload.len() as u32, format::crc(payload)));
                            offsets.push((offset, written));
                        }
                        Ok(())
                    },
                )?;
                let _builder = BuilderSlot::enter()?;
                let mut offsets = offsets.into_iter();
                let written = left_out.keys(&inputs)?.map(|item| {
                    let (n, slot) = item?;
                    let index = &inputs[n].index;
                    let key = index.key(slot)?;
                    Ok(if index.deleted(slot) {
                        crate::segment::Written::Delete { key }
                    } else {
                        let (len, checksum, version) = index.stored_record(slot)?;
                        let (offset, written) = offsets
                            .next()
                            .ok_or_else(|| Error::Corrupt("merge copy offsets".into()))?;
                        let (len, checksum) = written.unwrap_or((len, checksum));
                        crate::segment::Written::Put {
                            key,
                            offset,
                            len,
                            checksum,
                            version,
                        }
                    })
                });
                let builder = Builder::from_written(
                    &source.path(&dir, "idx"),
                    sequence,
                    source.end,
                    source.checksum,
                    written,
                )?;
                if offsets.next().is_some() {
                    return Err(Error::Corrupt("merge copy offsets".into()));
                }
                let paired: Vec<_> = inputs
                    .iter()
                    .zip(&maps)
                    .map(|(run, map)| (run.index.as_ref(), map.as_slice()))
                    .collect();
                let mut built = builder.finish_reused(&paired)?;
                if let Some(words) = words {
                    let pending = words?
                        .join()
                        .map_err(|_| Error::Invalid("merge word thread panicked".into()))??;
                    if let Some(pending) = pending {
                        finish_merged_words(pending, &dir, &source, &built)?;
                    }
                }
                if mtime_order
                    && let Some(order) = merged_order(&dir, &source, &built, &inputs, &maps)
                {
                    built.set_order(order);
                }
                if dictionary {
                    built.set_needs_seal();
                }
                open_source_built(&dir, source, built)
                    .map(|run| JobOutput::Replace(run, Some(origins)))
            })
        };
        let given_up = stop.clone();
        let handle = std::thread::spawn(move || {
            // First in, last out: after everything the merge held.
            let _memory = crate::heap::GiveBack;
            match work() {
                Err(e) if maintenance::cancelled(&e, &given_up) => Ok(JobOutput::Cancelled),
                output => output,
            }
        });
        Ok(Job {
            inputs: descriptors,
            output_id: id,
            handle,
            cancel: None,
            revision: false,
            stop,
        })
    }
    fn install(&mut self, job: Job) -> Result<bool> {
        let _profile = profile::phase(
            self.write_profile.is_some(),
            "merge.install",
            self.sequence,
            self.active.id,
        );
        let _writer = crate::access::WriterScope::enter();
        let join_profile = profile::phase(
            self.write_profile.is_some(),
            "merge.join",
            self.sequence,
            self.active.id,
        );
        let before = (self.runs.iter())
            .position(|run| Some(&run.source) == job.inputs.first())
            .and_then(|at| at.checked_sub(1))
            .map(|at| self.runs[at].source.id);
        let output = job
            .handle
            .join()
            .map_err(|_| Error::Invalid("compaction worker panicked".into()))
            .and_then(|output| output);
        drop(join_profile);
        let result = output.and_then(|output| self.install_output(&job.inputs, output, true));
        if result.is_err() {
            self.discard_unpublished(job.output_id..job.output_id + 1);
        }
        let result = self.without_damaged(result, &job.inputs);
        if job.stop.is_some() {
            self.merged_group(&result, before, job.output_id);
        }
        result
    }
    fn install_output(
        &mut self,
        inputs: &[Source],
        output: JobOutput,
        collect: bool,
    ) -> Result<bool> {
        let _writer = crate::access::WriterScope::enter();
        if matches!(output, JobOutput::Cancelled) {
            return Ok(false);
        }
        let Some(start) = self
            .runs
            .windows(inputs.len())
            .position(|window| window.iter().map(|r| &r.source).eq(inputs.iter()))
        else {
            return Err(Error::Corrupt("compaction inputs changed".into()));
        };
        let (replacement, origins) = match output {
            JobOutput::Replace(run, origins) => (vec![run], origins),
            JobOutput::Retire => {
                let inputs = &self.runs[start..start + inputs.len()];
                (vec![], Some(Origins::new(inputs)))
            }
            JobOutput::Cancelled => unreachable!(),
        };
        let mut descriptors = self.descriptors();
        descriptors.splice(
            start..start + inputs.len(),
            replacement.iter().map(|r| r.source.clone()),
        );
        let id = self.allocate()?;
        self.publish(
            id,
            &Manifest {
                version: 3,
                runs: descriptors,
                active: self.active.clone(),
            },
        )?;
        let before = start.checked_sub(1).map(|n| self.runs[n].source.id);
        self.mask_cache
            .get_mut()
            .map_err(|_| Error::Corrupt("visibility cache poisoned".into()))?
            .replaced(before, inputs, replacement.first().map(|r| r.source.id));
        let old: Vec<Run> = (self.runs)
            .splice(start..start + inputs.len(), replacement)
            .collect();
        for old in &old {
            self.retired
                .push((old.source.clone(), Arc::downgrade(&old.index)));
        }
        self.refresh_snapshots_replaced(origins.as_ref().map(|o| (inputs, o)))?;
        // Their files are removed once these are closed.
        self.syncers.close(old);
        if collect {
            // What is still being closed, at the next poll.
            self.background_revision.collect |= cfg!(windows);
            self.try_reclaim();
        }
        Ok(true)
    }
    pub(crate) fn poll_compaction(&mut self) -> Result<bool> {
        Ok(self.poll_normal_compaction()? || self.finish_background_revision(false)?)
    }
    fn poll_normal_compaction(&mut self) -> Result<bool> {
        self.healthy()?;
        self.ensure_sources()?;
        let finished = |j: &mut Job| j.handle.is_finished();
        match (self.small_job.take_if(finished)).or_else(|| self.job.take_if(finished)) {
            Some(job) => self.install(job),
            None => Ok(false),
        }
    }
    pub(crate) fn wait_for_compaction(&mut self) -> Result<bool> {
        let merged = self.wait_for_merge()?;
        Ok(self.finish_background_revision(true)? || merged)
    }
    /// Before a large streamed commit writes its run: drain the WAL prefix
    /// worker (ordering), install a finished merge, and wait for a running
    /// merge only when runs have piled up, for a merge of small runs if one
    /// is running or can start. Otherwise the merge keeps running
    /// beside this commit; the single source-writer and single-builder slots
    /// still serialize the heavy phases, and the shared working pool bounds
    /// the overlap.
    pub(super) fn drain_for_large_commit(&mut self) -> Result<()> {
        self.healthy()?;
        let flushed = self.light_flush_ready(true);
        self.beside_commit(flushed)?;
        let merged = if self.too_many_runs() {
            self.relieve_runs()
        } else {
            self.poll_normal_compaction()
        };
        self.beside_commit(merged)
    }
    /// Commits go on past a failed merge only up to the run limit: every run
    /// keeps files open, and a disk with room for small commits but not for a
    /// merge would collect them without end. From there on a commit first
    /// tries the merge again, and is refused with its error.
    pub(super) fn merge_backlog(&mut self) -> Result<()> {
        if self.background_error.is_some() && self.too_many_runs() {
            self.start_compaction_mode(true)?;
            self.wait_for_merge()?;
            self.background_error = None;
        }
        Ok(())
    }
    /// The result of a merge or revision for a commit, which does not need
    /// one: an I/O error there published nothing, the old runs stay, and the
    /// commit neither fails for it nor, once published, reports it as its own.
    pub(super) fn beside_commit(&mut self, result: Result<bool>) -> Result<()> {
        match result {
            Err(Error::Io(e)) if !self.poisoned => {
                self.background_error = Some(Error::Io(e));
                Ok(())
            }
            other => other.map(drop),
        }
    }
    /// The inputs of a step of `merge_all`: no commit waits for that one.
    fn long_merged(&self) -> BTreeSet<u64> {
        (self.job.iter().filter(|job| job.stop.is_some()))
            .flat_map(|job| &job.inputs)
            .map(|source| source.id)
            .collect()
    }
    fn too_many_runs(&self) -> bool {
        self.runs.len() >= PENDING_RUN_LIMIT
            && mergeable(&self.descriptors(), &self.long_merged(), self.large_merge)
                >= PENDING_RUN_LIMIT
    }
    fn relieve_runs(&mut self) -> Result<bool> {
        if self.job.as_ref().is_some_and(|j| j.handle.is_finished()) {
            return self.poll_normal_compaction();
        }
        self.start_small_merge(true)?;
        match self.small_job.take() {
            Some(job) => self.install(job),
            None => self.wait_for_merge(),
        }
    }
    fn wait_for_merge(&mut self) -> Result<bool> {
        self.healthy()?;
        self.light_flush_ready(true)?;
        let mut merged = false;
        while let Some(job) = self.small_job.take().or_else(|| self.job.take()) {
            merged |= self.install(job)?;
        }
        Ok(merged)
    }
    /// Advance maintenance by one step between writes or while the writer is
    /// idle. Finished work can publish or collect files. An unfinished revision
    /// worker is never joined here. Returns whether this call made progress.
    pub(crate) fn maintenance_tick(&mut self) -> Result<bool> {
        self.healthy()?;
        if let Some(error) = self.background_error.take() {
            return Err(error);
        }
        self.ensure_sources()?;
        if self.light_flush_ready(false)? {
            return Ok(true);
        }
        if self.collect_derived(false)? {
            return Ok(true);
        }
        // Before the next revision: it could take the runs again and again.
        self.request_large_merge();
        if self.poll_compaction()?
            || self.collect_background_revision()?
            || (!self.check_running()
                && !self.merge_all_waits()
                && self.schedule_background_revision()?)
        {
            return Ok(true);
        }
        // A damaged cache makes every search of its run scan documents: its
        // rebuild goes before new merges and flushes.
        if self.damaged_index_runs() > 0 && self.start_derived()? {
            return Ok(true);
        }
        // A check the host asked for goes before new merges: one that meets a
        // damaged document fails, and the check is what names it.
        if self.check_step() {
            return Ok(true);
        }
        if self.advance_merge_all()? {
            return Ok(true);
        }
        if self.job.is_some() || self.background_revision.pending() {
            if !self.merge_all_waits() && self.start_small_merge(false)? {
                return Ok(true);
            }
            // The merge or revision runs on its own thread. Caches for the
            // runs it does not read are built beside it: under a steady write
            // load a merge is nearly always running, and new runs would
            // otherwise search without gram lists or order caches until the
            // writes stop.
            // Then the background check of the caches present at open.
            return Ok(self.start_derived()? || self.scrub_step());
        }
        if !self.merge_all_waits() && self.start_normal_compaction(false)? {
            return Ok(true);
        }
        if self.start_light_flush()? {
            return Ok(true);
        }
        // Lowest priority: never delays flush, merge or revision work.
        if self.start_derived()? {
            return Ok(true);
        }
        // Background check of the caches present at open: damage is found
        // and rebuilt here instead of in a search.
        Ok(self.scrub_step())
    }
    /// One synchronous idle notification drains flush/merge/revision jobs and
    /// retries orphan collection. Use poll_maintenance for a live write loop.
    /// Experimental derived caches (word dictionary, mtime order) are only
    /// started here; see `wait_for_derived_indexes`.
    /// Readers retain their snapshots; a long-lived pin can retain disk space.
    /// Files written since the last call are read back and verified; older ones
    /// are not. `check_now` and `start_check` read every file again: call one
    /// from time to time to find damage in documents that nothing reads.
    pub fn maintain_idle(&mut self) -> Result<Stats> {
        // Whatever failed is tried again here and reports for itself.
        self.background_error = None;
        self.large_merges.retry();
        self.flush()?;
        self.wait_for_compaction()?;
        loop {
            while self.start_compaction()? {
                self.wait_for_compaction()?;
            }
            if !self.request_large_merge() {
                break;
            }
            while self.merge_all.is_some() {
                self.wait_for_compaction()?;
                self.advance_merge_all()?;
            }
        }
        self.collect_finished_derived()?;
        // Advance above abandoned unpublished IDs before collecting their files.
        // This preserves allocator high-water safety without a new disk counter.
        let id = self.allocate()?;
        self.publish(
            id,
            &Manifest {
                version: 3,
                runs: self.descriptors(),
                active: self.active.clone(),
            },
        )?;
        self.refresh_snapshots()?;
        self.check_runs(true)?;
        crate::reclaim::collect_open_temporaries(&self.dir, &self.derived.building())?;
        self.syncers.closed();
        self.collect_unused()?;
        self.remove_unlisted_order_caches()?;
        self.save_masks(true);
        // Derived caches are built after this call returns; the runs are
        // sealed by now, so their reopen is cheap. Results install on later
        // commits or polls, or wait with wait_for_derived_indexes.
        self.start_derived_background()?;
        self.stats()
    }
    pub fn stats(&self) -> Result<Stats> {
        self.healthy()?;
        Ok(Stats {
            documents: self.count,
            sequence: self.sequence,
            generation: self.generation,
            log_bytes: self.log.metadata()?.len(),
            disk_index_bytes: self.runs.iter().map(|r| r.index.bytes).sum(),
            disk_posting_entries: self.runs.iter().map(|r| r.index.posting_entries).sum(),
            delta_keys: self.shadow.len(),
            segments: self.runs.len(),
            compaction_running: self.jobs().next().is_some() || self.background_revision.pending(),
            source_bytes: self.runs.iter().map(|r| r.source.end).sum::<u64>()
                + self.log.metadata()?.len(),
            word_index_bytes: self.word_index_bytes(),
            order_index_bytes: self.order_index_bytes(),
            sorted_index_bytes: self.sorted_index_bytes(),
        })
    }
}
/// The directory lock, shared by the database and its snapshots; the last one
/// releases it. Not left to closing the file: on Linux a process the host is
/// starting on another thread holds a copy of the handle until its `exec`, and
/// an open right after a close would be refused as `Locked`.
struct DirLock(File);
impl Drop for DirLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        self.background_revision.cancel();
        if let Some(pending) = self.light_flush.take() {
            pending.finish();
        }
        for job in [self.job.take(), self.small_job.take()]
            .into_iter()
            .flatten()
        {
            if let Some(stop) = &job.stop {
                stop.cancel();
            }
            let _ = job.handle.join();
            if job.stop.is_some() && !self.poisoned {
                self.discard_unpublished(job.output_id..job.output_id + 1);
            }
        }
        self.finish_derived_on_close();
        self.background_revision.finish_on_close();
        self.save_masks(false);
        // Before the lock goes: the next owner finds no removal under way.
        self.syncers.closed();
        self.helpers.close();
    }
}

#[cfg(test)]
mod dictionary_tests;
#[cfg(test)]
mod options_tests;
#[cfg(test)]
mod range_cache_tests;
#[cfg(test)]
mod reclaim_tests;

#[cfg(test)]
mod strict_open_tests;

#[cfg(test)]
mod sealed_tests;

#[cfg(test)]
mod recorded_tests;

#[cfg(test)]
mod commit_words_tests;
#[cfg(test)]
mod compressed_tests;
#[cfg(test)]
mod disk_fault_tests;
#[cfg(test)]
mod integrity_tests;
#[cfg(test)]
mod parts_tests;
#[cfg(test)]
mod power_loss_tests;
#[cfg(test)]
mod recover_tests;
