//! Volatile publication only. Sources and codecs remain owned by the writer.
use super::*;
use std::sync::{
    Mutex, MutexGuard, RwLock, TryLockError, Weak,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Instant;
thread_local! {static REFERENCE_MASKS:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}

#[derive(Clone)]
pub struct SnapshotReader {
    context: Arc<Context>,
}
#[derive(Clone)]
pub struct Snapshot {
    data: Arc<Data>,
}
#[derive(Default, Debug, Clone, serde::Serialize)]
pub struct SnapshotAdmission {
    pub contended: bool,
    pub wait_ns: u64,
    pub elapsed_ns: u64,
}
#[derive(Default, Debug, Clone, serde::Serialize)]
pub struct SnapshotRelease {
    pub writer_wait_ns: u64,
    pub max_writer_wait_ns: u64,
    pub cache_wait: crate::SnapshotReadWait,
    pub cleanup_ns: u64,
    pub reclaimed_files: usize,
    pub cleanup_error: Option<String>,
}
#[derive(Default, Debug, Clone, serde::Serialize)]
pub struct SnapshotPublication {
    pub publications: u64,
    pub prepare_ns: u64,
    pub max_prepare_ns: u64,
    pub pointer_ns: u64,
    pub old_view_release_ns: u64,
    pub mask_full_rebuilds: u64,
    /// Publications whose masks came from the writer's visibility cache.
    pub mask_writer_cache_publications: u64,
    pub mask_incremental_publications: u64,
    pub mask_keys_scanned: u64,
    pub mask_prepare_ns: u64,
    pub wal_reader_open_ns: u64,
    pub state_clone_ns: u64,
}
#[derive(Default)]
struct Counters {
    publications: AtomicU64,
    prepare: AtomicU64,
    max_prepare: AtomicU64,
    pointer: AtomicU64,
    old_release: AtomicU64,
    mask_full: AtomicU64,
    mask_writer_cache: AtomicU64,
    mask_incremental: AtomicU64,
    mask_keys: AtomicU64,
    mask_ns: AtomicU64,
    wal_ns: AtomicU64,
    clone_ns: AtomicU64,
}
pub(super) struct Context {
    current: RwLock<Option<Arc<Data>>>,
    pub(super) gc: Arc<Reclaimer>,
    counters: Counters,
    /// A read handle for the next snapshot of the active WAL with this id,
    /// opened when the WAL was created (`Database::new_active_wal`).
    wal_reader: Mutex<Option<(u64, File)>>,
}
impl Context {
    /// `f` of the view readers get now, if there is one.
    pub(super) fn published<R>(&self, f: impl FnOnce(&Database) -> Option<R>) -> Option<R> {
        let current = self.current.read().ok()?.clone()?;
        f(current.view.as_ref()?)
    }
}
struct Pins {
    sources: Vec<(Kind, u64)>,
}
struct Data {
    view: Option<Database>,
    pins: Option<Arc<Pins>>,
    gc: Arc<Reclaimer>,
}
#[derive(Default)]
struct GcState {
    generation: u64,
    root: Vec<u8>,
    live: BTreeSet<(Kind, u64)>,
    retired: Vec<(Source, Weak<DiskIndex>)>,
    pins: Vec<Weak<Pins>>,
    pending: bool,
}
pub(super) struct Reclaimer {
    dir: PathBuf,
    _lock: Arc<super::DirLock>,
    state: Mutex<GcState>,
    writer_active: AtomicBool,
    turn: crate::reclaim::Turn,
}
pub(super) struct WriterGuard<'a> {
    _guard: MutexGuard<'a, GcState>,
    gc: &'a Reclaimer,
}
impl Drop for WriterGuard<'_> {
    fn drop(&mut self) {
        self.gc.writer_active.store(false, Ordering::Release);
    }
}
impl Reclaimer {
    pub(super) fn content_pending(&self) -> Result<bool> {
        self.state
            .lock()
            .map(|state| state.pending)
            .map_err(|_| Error::Poisoned)
    }

    pub(super) fn content_state(&self) -> Result<(bool, BTreeSet<(Kind, u64)>)> {
        let state = self.state.lock().map_err(|_| Error::Poisoned)?;
        let pins = state
            .pins
            .iter()
            .filter_map(Weak::upgrade)
            .flat_map(|pin| pin.sources.clone())
            .collect();
        Ok((state.pending, pins))
    }

    pub(super) fn writer_guard(&self) -> Result<WriterGuard<'_>> {
        let guard = self
            .state
            .lock()
            .map_err(|_| Error::Corrupt("snapshot GC mutex poisoned".into()))?;
        self.writer_active.store(true, Ordering::Release);
        Ok(WriterGuard {
            _guard: guard,
            gc: self,
        })
    }
    /// `checked`: the caller has just found `state.generation` to be the
    /// latest publication and read `state.root` from it (the writer, which
    /// holds the database lock, so no other publication can follow).
    fn removal(
        &self,
        state: &mut GcState,
        checked: bool,
    ) -> Result<Option<crate::reclaim::Removal>> {
        if state.generation == 0 {
            return Ok(None);
        }
        if !checked {
            if manifest::inventory(&self.dir)?.0 != Some(state.generation) {
                return Ok(None);
            }
            if fs::read(manifest::path(&self.dir, state.generation, "ready"))? != state.root {
                return Err(Error::Corrupt(
                    "snapshot reclaim publication changed".into(),
                ));
            }
        }
        let mut live = state.live.clone();
        state.retired.retain(|(_, w)| w.strong_count() != 0);
        live.extend(state.retired.iter().map(|(s, _)| (s.kind, s.id)));
        state.pins.retain(|p| p.strong_count() != 0);
        for weak in &state.pins {
            if let Some(pin) = weak.upgrade() {
                live.extend(pin.sources.iter().copied());
            }
        }
        state.pending = live.iter().any(|id| !state.live.contains(id));
        Ok(Some(crate::reclaim::Removal {
            dir: self.dir.clone(),
            generation: state.generation,
            live,
            turn: self.turn.clone(),
        }))
    }
    /// `root`: the bytes of publication `generation`, which the writer has
    /// just found to be the latest and checked against its own state.
    pub(super) fn writer_removal(
        &self,
        generation: u64,
        root: Vec<u8>,
        live: BTreeSet<(Kind, u64)>,
        retired: Vec<(Source, Weak<DiskIndex>)>,
    ) -> Result<Option<crate::reclaim::Removal>> {
        let mut guard = self.writer_guard()?;
        guard._guard.generation = generation;
        guard._guard.root = root;
        guard._guard.live = live;
        guard._guard.retired = retired;
        self.removal(&mut guard._guard, true)
    }
    fn release(&self) -> SnapshotRelease {
        let start = Instant::now();
        let mut report = SnapshotRelease::default();
        let guard = match self.state.try_lock() {
            Ok(g) => Ok(g),
            Err(TryLockError::WouldBlock) => {
                let writer = self.writer_active.load(Ordering::Acquire);
                let waited = Instant::now();
                let g = self.state.lock();
                if writer {
                    report.writer_wait_ns = waited.elapsed().as_nanos() as u64;
                    report.max_writer_wait_ns = report.writer_wait_ns;
                }
                g
            }
            Err(TryLockError::Poisoned(e)) => Err(e),
        };
        match guard {
            Ok(mut state) => {
                let removal = if state.pending {
                    self.removal(&mut state, false)
                } else {
                    Ok(None)
                };
                // A commit can need the state while the files are removed.
                drop(state);
                if let Some(removed) = removal
                    .and_then(|r| r.map(|r| r.run()).transpose())
                    .transpose()
                {
                    match removed {
                        Ok(s) => report.reclaimed_files = s.removed_files,
                        Err(e) => report.cleanup_error = Some(e.to_string()),
                    }
                }
            }
            Err(_) => report.cleanup_error = Some("snapshot GC mutex poisoned".into()),
        }
        report.cleanup_ns = start.elapsed().as_nanos() as u64;
        report
    }
}
impl Data {
    fn release(&mut self) -> SnapshotRelease {
        if self.view.is_none() {
            return Default::default();
        }
        drop(self.view.take());
        drop(self.pins.take());
        self.gc.release()
    }
}
impl Drop for Data {
    fn drop(&mut self) {
        let _ = self.release();
    }
}
impl SnapshotReader {
    pub(crate) fn publication_stats(&self) -> SnapshotPublication {
        let c = &self.context.counters;
        SnapshotPublication {
            publications: c.publications.load(Ordering::Relaxed),
            prepare_ns: c.prepare.load(Ordering::Relaxed),
            max_prepare_ns: c.max_prepare.load(Ordering::Relaxed),
            pointer_ns: c.pointer.load(Ordering::Relaxed),
            old_view_release_ns: c.old_release.load(Ordering::Relaxed),
            mask_full_rebuilds: c.mask_full.load(Ordering::Relaxed),
            mask_writer_cache_publications: c.mask_writer_cache.load(Ordering::Relaxed),
            mask_incremental_publications: c.mask_incremental.load(Ordering::Relaxed),
            mask_keys_scanned: c.mask_keys.load(Ordering::Relaxed),
            mask_prepare_ns: c.mask_ns.load(Ordering::Relaxed),
            wal_reader_open_ns: c.wal_ns.load(Ordering::Relaxed),
            state_clone_ns: c.clone_ns.load(Ordering::Relaxed),
        }
    }
    pub fn acquire(&self) -> Result<Snapshot> {
        self.acquire_timed().map(|(s, _)| s)
    }
    /// Includes pointer-lock contention only; query/release timing is separate.
    pub(crate) fn acquire_timed(&self) -> Result<(Snapshot, SnapshotAdmission)> {
        let start = Instant::now();
        let mut admission = SnapshotAdmission::default();
        let guard = match self.context.current.try_read() {
            Ok(g) => g,
            Err(TryLockError::WouldBlock) => {
                admission.contended = true;
                let at = Instant::now();
                let g = self
                    .context
                    .current
                    .read()
                    .map_err(|_| Error::Corrupt("snapshot publication poisoned".into()))?;
                admission.wait_ns = at.elapsed().as_nanos() as u64;
                g
            }
            Err(_) => return Err(Error::Corrupt("snapshot publication poisoned".into())),
        };
        let data = guard
            .as_ref()
            .ok_or_else(|| Error::Invalid("snapshot has not been published".into()))?
            .clone();
        drop(guard);
        admission.elapsed_ns = start.elapsed().as_nanos() as u64;
        Ok((Snapshot { data }, admission))
    }
}
impl Snapshot {
    /// Visit visible keys in key order without reading document payloads.
    pub fn visit_keys(&self, visit: impl FnMut(&Key) -> Result<()>) -> Result<()> {
        self.view().visit_content_keys(visit)
    }

    pub(crate) fn view(&self) -> &Database {
        self.data.view.as_ref().unwrap()
    }
    pub fn sequence(&self) -> u64 {
        self.view().sequence
    }
    pub fn generation(&self) -> u64 {
        self.view().generation
    }
    pub fn document_count(&self) -> usize {
        self.view().count
    }
    pub fn get(&self, key: &Key) -> Result<Option<StoredDocument>> {
        self.view().get(key)
    }
    /// `Database::get_fields` on this snapshot.
    pub fn get_fields(
        &self,
        key: &Key,
    ) -> Result<Option<std::collections::BTreeMap<String, serde_json::Value>>> {
        self.view().get_fields(key)
    }
    /// `Database::search` on this snapshot.
    pub fn search(&self, query: &Query) -> Result<crate::Page> {
        self.view().search(query)
    }
    /// `Database::damaged_index_runs` of this snapshot's runs.
    pub fn damaged_index_runs(&self) -> usize {
        self.view().damaged_index_runs()
    }
    /// `Database::search_cancellable` on this snapshot.
    pub fn search_cancellable(
        &self,
        query: &Query,
        token: &crate::CancelToken,
    ) -> Result<crate::Page> {
        self.view().search_cancellable(query, token)
    }
    pub(crate) fn search_with_waits_page(
        &self,
        query: &Query,
    ) -> Result<(crate::Page, crate::SnapshotReadWait)> {
        let tracking = crate::access::ReadScope::enter();
        let page = self.view().search_exact(query, None)?;
        Ok((page, tracking.finish()))
    }
    /// Ordinary Drop has identical cleanup semantics. Explicit release exposes
    /// the last-reader GC wait and I/O, so benchmarks cannot hide that latency.
    pub fn release(self) -> SnapshotRelease {
        let tracking = crate::access::ReadScope::enter();
        // into_inner atomically decrements the reference count. With try_unwrap,
        // two concurrent unsuccessful attempts could both drop their Arc and
        // one perform final-reader GC in the unreported Err branch.
        let mut report = match Arc::into_inner(self.data) {
            Some(mut data) => data.release(),
            None => SnapshotRelease::default(),
        };
        report.cache_wait = tracking.finish();
        report.writer_wait_ns += report.cache_wait.writer_wait_ns;
        report.max_writer_wait_ns = report
            .max_writer_wait_ns
            .max(report.cache_wait.max_writer_wait_ns);
        report
    }
}
/// Runs that one output replaced, and where its slots came from.
type Replaced<'a> = (&'a [Source], &'a Origins);
impl Database {
    /// Volatile, calling-thread-only benchmark control. No persisted setting;
    /// ordinary callers keep replacement-mask reuse enabled.
    #[doc(hidden)]
    pub fn snapshot_mask_reference_for_diagnostics(enabled: bool) -> impl Drop {
        struct Restore(bool, std::marker::PhantomData<std::rc::Rc<()>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                REFERENCE_MASKS.with(|s| s.set(self.0));
            }
        }
        Restore(
            REFERENCE_MASKS.with(|s| s.replace(enabled)),
            std::marker::PhantomData,
        )
    }
    fn hide_snapshot_shadow<'a>(
        &self,
        masks: &mut [Vec<u64>],
        keys: impl Iterator<Item = &'a DeltaKey>,
        start: usize,
    ) -> Result<()> {
        for key in keys {
            for (run, mask) in self.runs.iter().zip(masks.iter_mut()).skip(start) {
                if let Some(slot) = run.index.find(key)? {
                    mask[slot as usize / 64] |= 1u64 << (slot % 64);
                }
            }
        }
        Ok(())
    }
    pub(crate) fn snapshot_publication_stats(&self) -> Option<SnapshotPublication> {
        self.snapshot_context
            .as_ref()
            .map(|c| SnapshotReader { context: c.clone() }.publication_stats())
    }
    fn snapshot_masks(&self, replaced: Option<Replaced>) -> Result<Vec<Vec<u64>>> {
        // Unchanged immutable prefixes keep their resolved visibility. Only
        // appended runs can hide more keys; active-WAL shadowing is separate.
        if let Some(context) = &self.snapshot_context {
            let previous = context
                .current
                .read()
                .map_err(|_| Error::Corrupt("snapshot publication poisoned".into()))?
                .clone();
            if let Some(previous) = previous {
                let view = previous.view.as_ref().unwrap();
                if self.runs.len() >= view.runs.len()
                    && self
                        .runs
                        .iter()
                        .zip(&view.runs)
                        .all(|(a, b)| a.source == b.source)
                {
                    let cache = view
                        .mask_cache
                        .lock()
                        .map_err(|_| Error::Corrupt("visibility cache poisoned".into()))?;
                    let mut masks: Vec<_> = self
                        .runs
                        .iter()
                        .map(|r| vec![0u64; r.index.len().div_ceil(64)])
                        .collect();
                    let complete = view.runs.iter().zip(&mut masks).all(|(r, m)| {
                        cache.includes_shadow(r.source.id) && cache.apply(r.source.id, m).is_some()
                    });
                    drop(cache);
                    if complete {
                        let _phase = self.mask_phase("mask.append");
                        let mut scanned = 0u64;
                        for n in view.runs.len()..self.runs.len() {
                            let mut cursor = crate::segment::KeyCursor::default();
                            for id in 0..self.runs[n].index.len() {
                                let key =
                                    self.runs[n].index.snapshot_key(id as u32, &mut cursor)?;
                                scanned += 1;
                                for (run, mask) in self.runs[..n].iter().zip(&mut masks[..n]) {
                                    if let Some(slot) = run.index.find(&key)? {
                                        mask[slot as usize / 64] |= 1u64 << (slot % 64);
                                    }
                                }
                            }
                        }
                        self.hide_snapshot_shadow(
                            &mut masks,
                            self.shadow.difference(&view.shadow),
                            0,
                        )?;
                        self.hide_snapshot_shadow(
                            &mut masks,
                            self.shadow.intersection(&view.shadow),
                            view.runs.len(),
                        )?;
                        context
                            .counters
                            .mask_incremental
                            .fetch_add(1, Ordering::Relaxed);
                        context
                            .counters
                            .mask_keys
                            .fetch_add(scanned, Ordering::Relaxed);
                        return Ok(masks);
                    }
                }
                if let Some(masks) = self.replaced_snapshot_masks(view, replaced)? {
                    #[cfg(any(test, debug_assertions))]
                    assert_eq!(
                        masks,
                        self.full_snapshot_masks()?,
                        "replacement masks must match complete rebuild bit-for-bit"
                    );
                    return Ok(masks);
                }
            }
            if let Some(masks) = self.writer_snapshot_masks()? {
                #[cfg(any(test, debug_assertions))]
                assert_eq!(
                    masks,
                    self.full_snapshot_masks()?,
                    "writer-cached masks must match complete rebuild bit-for-bit"
                );
                context
                    .counters
                    .mask_writer_cache
                    .fetch_add(1, Ordering::Relaxed);
                return Ok(masks);
            }
            context.counters.mask_full.fetch_add(1, Ordering::Relaxed);
            context.counters.mask_keys.fetch_add(
                self.runs.iter().map(|r| r.index.len() as u64).sum(),
                Ordering::Relaxed,
            );
        }
        self.full_snapshot_masks()
    }
    /// The writer's visibility cache, used as its own searches use it. Open
    /// builds it from the runs (disjoint key ranges are not read). It is used
    /// only while every entry covers the newest run. Shadowed keys are hidden
    /// afterwards. The first publication after open takes this instead of
    /// merging every key of every run.
    fn writer_snapshot_masks(&self) -> Result<Option<Vec<Vec<u64>>>> {
        if REFERENCE_MASKS.with(std::cell::Cell::get) {
            return Ok(None);
        }
        let mut masks: Vec<_> = self
            .runs
            .iter()
            .map(|r| vec![0u64; r.index.len().div_ceil(64)])
            .collect();
        let newest = self.runs.last().map_or(0, |r| r.source.id);
        {
            let cache = self
                .mask_cache
                .lock()
                .map_err(|_| Error::Corrupt("visibility cache poisoned".into()))?;
            if !self
                .runs
                .iter()
                .zip(&mut masks)
                .all(|(r, m)| matches!(cache.apply(r.source.id, m), Some((t, _)) if t == newest))
            {
                return Ok(None);
            }
        }
        self.hide_snapshot_shadow(&mut masks, self.shadow.iter(), 0)?;
        Ok(Some(masks))
    }
    /// Reuse unchanged sides of one contiguous replacement. Keys (including
    /// tombstones) and output order are checked, never inferred from a record
    /// count. A key the replacement left out must have been hidden: the newer
    /// run that hid it hides it in the older runs too, so no other mask
    /// changes. Anything else uses the full reference. `replaced`: what the
    /// worker that wrote the replacement knows of its slots; no key is read then.
    fn replaced_snapshot_masks(
        &self,
        previous: &Database,
        replaced: Option<Replaced>,
    ) -> Result<Option<Vec<Vec<u64>>>> {
        if REFERENCE_MASKS.with(std::cell::Cell::get) {
            return Ok(None);
        }
        if self.shadow != previous.shadow {
            return Ok(None);
        }
        let prefix = self
            .runs
            .iter()
            .zip(&previous.runs)
            .take_while(|(a, b)| a.source == b.source)
            .count();
        let suffix = self.runs[prefix..]
            .iter()
            .rev()
            .zip(previous.runs[prefix..].iter().rev())
            .take_while(|(a, b)| a.source == b.source)
            .count();
        let old_end = previous.runs.len() - suffix;
        let new_end = self.runs.len() - suffix;
        if new_end > prefix + 1 || old_end <= prefix {
            return Ok(None);
        }
        let cache = previous
            .mask_cache
            .lock()
            .map_err(|_| Error::Corrupt("visibility cache poisoned".into()))?;
        let mut old: Vec<_> = previous
            .runs
            .iter()
            .map(|r| vec![0u64; r.index.len().div_ceil(64)])
            .collect();
        if !previous.runs.iter().zip(&mut old).all(|(r, m)| {
            cache.includes_shadow(r.source.id) && cache.apply(r.source.id, m).is_some()
        }) {
            return Ok(None);
        }
        drop(cache);
        let _phase = self.mask_phase("mask.replace");
        // None: the replacement left nothing.
        let output = (new_end > prefix).then(|| &self.runs[prefix].index);
        let len = output.map_or(0, |o| o.len());
        let inputs = &previous.runs[prefix..old_end];
        let carried = replaced
            .filter(|(sources, _)| inputs.iter().map(|r| &r.source).eq(sources.iter()))
            .and_then(|(_, origins)| origins.carry(inputs, &old[prefix..old_end], len));
        let known = carried.is_some();
        let mut mask = carried.unwrap_or_else(|| vec![0u64; len.div_ceil(64)]);
        let mut cursor = crate::segment::KeyCursor::default();
        let mut count = 0usize;
        let keys = (!known).then(|| MergeKeys::new(inputs)).transpose()?;
        for item in keys.into_iter().flatten() {
            let (input, slot) = item?;
            let hidden = old[prefix + input][slot as usize / 64] & (1u64 << (slot % 64)) != 0;
            let kept = match output {
                Some(output) if count < len => {
                    output.snapshot_key(count as u32, &mut cursor)?
                        == previous.runs[prefix + input].index.key(slot)?
                }
                _ => false,
            };
            if !kept {
                if !hidden {
                    return Ok(None);
                }
                continue;
            }
            if hidden {
                mask[count / 64] |= 1u64 << (count % 64);
            }
            count += 1;
        }
        if !known && count != len {
            return Ok(None);
        }
        let scanned = if known {
            0
        } else {
            inputs.iter().map(|r| r.index.len() as u64).sum::<u64>() + count as u64
        };
        let mut masks = Vec::with_capacity(self.runs.len());
        masks.extend(old.drain(..prefix));
        masks.extend(output.map(|_| mask));
        masks.extend(old.drain(old_end - prefix..));
        if let Some(context) = &self.snapshot_context {
            context
                .counters
                .mask_incremental
                .fetch_add(1, Ordering::Relaxed);
            context
                .counters
                .mask_keys
                .fetch_add(scanned, Ordering::Relaxed);
        }
        Ok(Some(masks))
    }
    fn mask_phase(&self, name: &'static str) -> profile::Phase {
        let enabled = self.write_profile.is_some();
        profile::phase(enabled, name, self.sequence, self.active.id)
    }
    fn full_snapshot_masks(&self) -> Result<Vec<Vec<u64>>> {
        let _phase = self.mask_phase("mask.full");
        let mut cursors: Vec<_> = std::iter::repeat_with(crate::segment::KeyCursor::default)
            .take(self.runs.len())
            .collect();
        let mut masks: Vec<_> = self
            .runs
            .iter()
            .map(|r| {
                let len = r.index.len();
                let mut bits = vec![u64::MAX; len.div_ceil(64)];
                if len % 64 != 0 {
                    *bits.last_mut().unwrap() = (1u64 << (len % 64)) - 1;
                }
                bits
            })
            .collect();
        let mut heap = BinaryHeap::new();
        for (n, run) in self.runs.iter().enumerate() {
            if run.index.len() != 0 {
                heap.push(Reverse((
                    run.index.snapshot_key(0, &mut cursors[n])?,
                    n,
                    0u32,
                )));
            }
        }
        while let Some(Reverse((key, n, id))) = heap.pop() {
            let mut same = vec![(n, id)];
            while heap
                .peek()
                .is_some_and(|Reverse((next, _, _))| next == &key)
            {
                let Reverse((_, n, id)) = heap.pop().unwrap();
                same.push((n, id));
            }
            let &(selected, slot) = same.iter().max_by_key(|(n, _)| n).unwrap();
            masks[selected][slot as usize / 64] &= !(1u64 << (slot % 64));
            for (n, id) in same {
                let next = id + 1;
                if (next as usize) < self.runs[n].index.len() {
                    heap.push(Reverse((
                        self.runs[n].index.snapshot_key(next, &mut cursors[n])?,
                        n,
                        next,
                    )));
                }
            }
        }
        self.hide_snapshot_shadow(&mut masks, self.shadow.iter(), 0)?;
        Ok(masks)
    }
    /// Enable volatile snapshot publication. Existing APIs remain exclusive to
    /// the writer; readers use a separately cloned SnapshotReader.
    pub fn snapshot_reader(&mut self) -> Result<SnapshotReader> {
        self.healthy()?;
        self.ensure_sources()?;
        if self.snapshot_context.is_none() {
            let gc = Arc::new(Reclaimer {
                dir: self.dir.clone(),
                _lock: self._lock.clone(),
                state: Mutex::default(),
                writer_active: AtomicBool::new(false),
                turn: self.syncers.turn.clone(),
            });
            self.snapshot_context = Some(Arc::new(Context {
                current: RwLock::new(None),
                gc,
                counters: Counters::default(),
                wal_reader: Mutex::new(None),
            }));
            if let Err(e) = self.refresh_snapshots().and_then(|_| self.collect_unused()) {
                self.snapshot_context = None;
                return Err(e);
            }
        }
        Ok(SnapshotReader {
            context: self.snapshot_context.as_ref().unwrap().clone(),
        })
    }
    fn snapshot_view(&self, replaced: Option<Replaced>) -> Result<Database> {
        let _writer = crate::access::WriterScope::enter();
        self.healthy()?;
        self.ensure_sources()?;
        let phase = Instant::now();
        let mask_cache = {
            let masks = self.snapshot_masks(replaced)?;
            let mut cache = MaskCache::default();
            let newest = self.runs.last().map_or(0, |r| r.source.id);
            for (run, mask) in self.runs.iter().zip(masks) {
                cache.remember(run.source.id, newest, true, &mask);
            }
            cache
        };
        let mask_ns = phase.elapsed().as_nanos() as u64;
        if self.write_profile.is_some() {
            profile::record("snapshot.mask", self.sequence, self.active.id, mask_ns);
        }
        let phase = Instant::now();
        // Keep a READ-ONLY WAL handle independent from the writer's handle.
        // Duplicating the previous read handle avoids a pathname reopen on
        // every commit. All snapshot WAL reads use explicit offsets; no reader
        // relies on its file cursor or aliases the writer's append cursor.
        let previous = self
            .snapshot_context
            .as_ref()
            .map(|context| {
                context
                    .current
                    .read()
                    .map(|g| g.clone())
                    .map_err(|_| Error::Corrupt("snapshot publication poisoned".into()))
            })
            .transpose()?
            .flatten();
        let log = match previous
            .as_ref()
            .and_then(|p| p.view.as_ref())
            .filter(|v| v.active.id == self.active.id)
        {
            Some(view) => {
                let _phase = profile::phase(
                    self.write_profile.is_some(),
                    "snapshot.wal_clone",
                    self.sequence,
                    self.active.id,
                );
                view.log.try_clone()?
            }
            None => {
                let ready = self
                    .snapshot_context
                    .as_ref()
                    .and_then(|c| c.wal_reader.lock().ok()?.take())
                    .filter(|(id, _)| *id == self.active.id);
                match ready {
                    Some((_, file)) => file,
                    None => {
                        let _phase = profile::phase(
                            self.write_profile.is_some(),
                            "snapshot.wal_open",
                            self.sequence,
                            self.active.id,
                        );
                        File::open(manifest::path(&self.dir, self.active.id, "fdb"))?
                    }
                }
            }
        };
        let wal_ns = phase.elapsed().as_nanos() as u64;
        if self.write_profile.is_some() {
            profile::record(
                "snapshot.wal_prepare",
                self.sequence,
                self.active.id,
                wal_ns,
            );
        }
        let phase = Instant::now();
        let view = Database {
            dir: self.dir.clone(),
            _lock: self._lock.clone(),
            log,
            active: self.active.clone(),
            generation: self.generation,
            next_id: self.next_id,
            sequence: self.sequence,
            count: self.count,
            runs: self.runs.clone(),
            retired: Vec::new(),
            shadow: self.shadow.clone(),
            delta_bytes: self.delta_bytes,
            options: self.options.clone(),
            job: None,
            small_job: None,
            part_rows: self.part_rows,
            merge_all: None,
            large_merges: Default::default(),
            large_merge: self.large_merge,
            background_revision: background_revision::State::default(),
            revision_reclamation: false,
            revision_responsive: self.revision_responsive,
            maintenance_activity: self.maintenance_activity.clone(),
            poisoned: false,
            background_error: None,
            mask_cache: Mutex::new(mask_cache),
            saved_masks: None,
            snapshot_context: None,
            light: self.light.clone(),
            streamed_wal_layer: self.streamed_wal_layer,
            light_flush: None,
            write_profile: None,
            syncers: Default::default(),
            helpers: Default::default(),
            derived: super::derived::State {
                disabled: true,
                ..Default::default()
            },
            integrity: Default::default(),
            damaged_runs: BTreeSet::new(),
            sorted_fields: self.sorted_fields.clone(),
            large_documents: self.large_documents,
        };
        if self.write_profile.is_some() {
            profile::record(
                "snapshot.state_clone",
                self.sequence,
                self.active.id,
                phase.elapsed().as_nanos() as u64,
            );
        }
        if let Some(context) = &self.snapshot_context {
            context
                .counters
                .mask_ns
                .fetch_add(mask_ns, Ordering::Relaxed);
            context.counters.wal_ns.fetch_add(wal_ns, Ordering::Relaxed);
            context
                .counters
                .clone_ns
                .fetch_add(phase.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
        Ok(view)
    }
    /// Creates the next active WAL. With snapshot readers, the read handle
    /// their next snapshot needs is opened with it, while the file is empty.
    pub(super) fn new_active_wal(
        &self,
        id: u64,
        sequence: u64,
    ) -> Result<(File, manifest::Active)> {
        let (log, read, active) = manifest::new_active_with_reader(
            &self.dir,
            id,
            sequence,
            self.snapshot_context.is_some(),
        )?;
        if let (Some(context), Some(read)) = (&self.snapshot_context, read) {
            *context
                .wal_reader
                .lock()
                .map_err(|_| Error::Corrupt("snapshot WAL reader poisoned".into()))? =
                Some((id, read));
        }
        Ok((log, active))
    }
    pub(super) fn refresh_snapshots(&mut self) -> Result<()> {
        self.refresh_snapshots_replaced(None)
    }
    /// Publish after one contiguous replacement of runs.
    pub(super) fn refresh_snapshots_replaced(&mut self, replaced: Option<Replaced>) -> Result<()> {
        let Some(context) = self.snapshot_context.clone() else {
            return Ok(());
        };
        let begin = Instant::now();
        let view = match self.snapshot_view(replaced) {
            Ok(v) => v,
            Err(e) => {
                self.poisoned = true;
                return Err(e);
            }
        };
        let mut sources: Vec<_> = view
            .runs
            .iter()
            .map(|r| (r.source.kind, r.source.id))
            .collect();
        sources.push((Kind::Legacy, view.active.id));
        let pins = Arc::new(Pins { sources });
        {
            let mut state = context
                .gc
                .state
                .lock()
                .map_err(|_| Error::Corrupt("snapshot GC mutex poisoned".into()))?;
            state.pins.retain(|p| p.strong_count() != 0);
            state.pins.push(Arc::downgrade(&pins));
        }
        let data = Arc::new(Data {
            view: Some(view),
            pins: Some(pins),
            gc: context.gc.clone(),
        });
        let preparation = begin.elapsed().as_nanos() as u64;
        if self.write_profile.is_some() {
            profile::record(
                "snapshot.prepare",
                self.sequence,
                self.active.id,
                preparation,
            );
        }
        let at = Instant::now();
        let old = context
            .current
            .write()
            .map_err(|_| Error::Corrupt("snapshot publication poisoned".into()))?
            .replace(data);
        let pointer = at.elapsed().as_nanos() as u64;
        let release = Instant::now();
        drop(old);
        if self.write_profile.is_some() {
            profile::record("snapshot.pointer", self.sequence, self.active.id, pointer);
            profile::record(
                "snapshot.old_release",
                self.sequence,
                self.active.id,
                release.elapsed().as_nanos() as u64,
            );
        }
        context
            .counters
            .prepare
            .fetch_add(preparation, Ordering::Relaxed);
        context
            .counters
            .max_prepare
            .fetch_max(preparation, Ordering::Relaxed);
        context
            .counters
            .pointer
            .fetch_add(pointer, Ordering::Relaxed);
        context
            .counters
            .old_release
            .fetch_add(release.elapsed().as_nanos() as u64, Ordering::Relaxed);
        context
            .counters
            .publications
            .fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod mask_tests;
#[cfg(test)]
mod publication_oracle;
#[cfg(test)]
mod tests;
