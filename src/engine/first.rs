//! Opt-in first page and bounded exact-query experiments. No persistent state.
use super::*;
use crate::CancelToken;
use crate::segment::first::{Candidates, Verifier};
use crate::{Count, MatchTotal, Page, SearchExecution, Sort};
use std::sync::{Condvar, Mutex, TryLockError};

thread_local! {static REFERENCE_WAIT:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
#[cfg(test)]
thread_local! {static FALLBACK_STEP:std::cell::RefCell<Option<Box<dyn FnOnce()>>>=const{std::cell::RefCell::new(None)};}
#[cfg(test)]
thread_local! {static WAIT_STEP:std::cell::RefCell<Option<Box<dyn FnOnce()>>>=const{std::cell::RefCell::new(None)};}

static WORKERS: Mutex<usize> = Mutex::new(4);
static AVAILABLE: Condvar = Condvar::new();
#[cfg(test)]
pub(super) static EXCLUSIVE_PERMIT_TEST: Mutex<()> = Mutex::new(());
pub(super) struct Permits(pub(super) usize);
impl Permits {
    pub(super) fn try_acquire(
        requested: usize,
        token: Option<&CancelToken>,
    ) -> Result<Option<Self>> {
        crate::cancel::check(token)?;
        let mut free = match WORKERS.try_lock() {
            Ok(free) => free,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Poisoned(_)) => return Err(Error::Poisoned),
        };
        crate::cancel::check(token)?;
        if *free == 0 {
            return Ok(None);
        }
        let n = requested.min(*free);
        *free -= n;
        Ok(Some(Self(n)))
    }
    #[cfg(test)]
    pub(super) fn acquire(requested: usize) -> Result<Self> {
        Self::acquire_cancel(requested, None)
    }
    fn acquire_cancel(requested: usize, token: Option<&CancelToken>) -> Result<Self> {
        let mut free = WORKERS.lock().map_err(|_| Error::Poisoned)?;
        while *free == 0 {
            crate::cancel::check(token)?;
            #[cfg(test)]
            WAIT_STEP.with(|s| {
                if let Some(step) = s.borrow_mut().take() {
                    step();
                }
            });
            free = if token.is_some() {
                AVAILABLE
                    .wait_timeout(free, std::time::Duration::from_millis(2))
                    .map_err(|_| Error::Poisoned)?
                    .0
            } else {
                AVAILABLE.wait(free).map_err(|_| Error::Poisoned)?
            };
        }
        crate::cancel::check(token)?;
        let n = requested.min(*free);
        *free -= n;
        Ok(Self(n))
    }
}
struct Frontier<'a> {
    cursors: Vec<Candidates<'a>>,
    heap: BinaryHeap<Reverse<(Key, usize, usize)>>,
    delta: Vec<Arc<Key>>,
    hits: Vec<crate::Hit>,
    verifier: Option<(usize, Verifier<'a>)>,
}
impl Drop for Permits {
    fn drop(&mut self) {
        if let Ok(mut free) = WORKERS.lock() {
            *free += self.0;
            AVAILABLE.notify_all();
        }
    }
}
/// Largest `limit` of a first page.
const FIRST_LIMIT: usize = 200;
/// Candidates verified serially before `search` hands the rest to workers.
const HYBRID_SERIAL: usize = 200;

pub(super) fn validate(q: &Query, e: SearchExecution, first: bool) -> Result<()> {
    validate_key(&Key::new(
        &q.scope,
        q.collection.as_deref().unwrap_or("_"),
        "_",
    ))?;
    if !(1..=4).contains(&e.verification_workers) || e.coalesce_gap_bytes > 64 * 1024 {
        return Err(Error::Invalid(
            "query execution: workers1..4, coalescing gap<=64KiB".into(),
        ));
    }
    if q.limit == 0
        || q.limit > if first { 200 } else { 1000 }
        || q.text.len() > 4096
        || q.exact.len() > 256
        || q.ranges.len() > 32
        || q.offset.checked_add(q.limit).is_none_or(|n| n > 4096)
        || (first && q.offset != 0)
    {
        return Err(Error::Invalid("first/experimental query limits".into()));
    }
    if q.exact.values().any(|v| v.is_array() || v.is_object())
        || q.ranges.iter().any(|r| r.min > r.max)
    {
        return Err(Error::Invalid("invalid query filters".into()));
    }
    if let Some(k) = &q.linked_to {
        validate_key(k)?;
        if k.scope != q.scope {
            return Err(Error::Invalid("cross-scope link query".into()));
        }
    }
    Ok(())
}
impl Database {
    /// Calling-thread-only diagnostic rollback; never persisted. True restores
    /// blocking admission, false selects the default single try/serial frontier.
    /// Exact/serial ignore this scope; dropping it restores the previous policy.
    #[doc(hidden)]
    pub fn hybrid_wait_reference_for_diagnostics(enabled: bool) -> impl Drop {
        struct Restore(bool, std::marker::PhantomData<std::rc::Rc<()>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                REFERENCE_WAIT.with(|s| s.set(self.0));
            }
        }
        Restore(
            REFERENCE_WAIT.with(|s| s.replace(enabled)),
            std::marker::PhantomData,
        )
    }
    fn hybrid_finish(
        &self,
        q: &Query,
        front: Frontier<'_>,
        token: Option<&CancelToken>,
        permits: Option<Permits>,
    ) -> Result<Page> {
        let Frontier {
            cursors,
            heap,
            delta,
            mut hits,
            mut verifier,
        } = front;
        let mut pending = vec![None; self.runs.len()];
        let mut delta_start = delta.len();
        for Reverse((_, n, id)) in heap {
            if n == self.runs.len() {
                delta_start = id;
            } else {
                pending[n] = Some(id as u32);
            }
        }
        struct Task<'a> {
            n: usize,
            cursor: Candidates<'a>,
            first: u32,
            verifier: Option<Verifier<'a>>,
        }
        let mut tasks = std::collections::VecDeque::new();
        for (n, cursor) in cursors.into_iter().enumerate() {
            if let Some(first) = pending[n] {
                let cached = if verifier.as_ref().is_some_and(|(old, _)| *old == n) {
                    verifier.take().map(|(_, v)| v)
                } else {
                    None
                };
                tasks.push_back(Task {
                    n,
                    cursor,
                    first,
                    verifier: cached,
                });
            }
        }
        let local_limit = q.limit - hits.len();
        let workers = permits.as_ref().map_or(1, |p| p.0);
        let tasks = Mutex::new(tasks);
        let work = || -> Result<Vec<(usize, Vec<u32>)>> {
            let mut result = Vec::new();
            loop {
                crate::cancel::check(token)?;
                let task = tasks.lock().map_err(|_| Error::Poisoned)?.pop_front();
                let Some(mut task) = task else {
                    break;
                };
                let index = &self.runs[task.n].index;
                let mut verify = match task.verifier.take() {
                    Some(v) => v,
                    None => Verifier::new_cancellable(index, q, SearchExecution::default(), token)?,
                };
                let mut id = Some(task.first);
                let mut accepted = Vec::new();
                while let Some(current) = id {
                    crate::cancel::check(token)?;
                    let matched = verify.one(current)?;
                    if matched {
                        accepted.push(current);
                        if accepted.len() == local_limit {
                            break;
                        }
                    }
                    task.cursor.verified(matched)?;
                    id = task.cursor.next()?;
                }
                result.push((task.n, accepted));
            }
            Ok(result)
        };
        let parts = std::thread::scope(|scope| -> Result<Vec<(usize, Vec<u32>)>> {
            let handles: Vec<_> = (1..workers).map(|_| scope.spawn(work)).collect();
            let mut result = work();
            for h in handles {
                match h.join() {
                    Ok(Ok(rows)) => {
                        if let Ok(all) = &mut result {
                            all.extend(rows);
                        }
                    }
                    Ok(Err(e)) => result = Err(e),
                    Err(_) => result = Err(Error::Poisoned),
                }
            }
            result
        })?;
        drop(permits);
        crate::cancel::check(token)?;
        let mut lists = vec![Vec::new(); self.runs.len()];
        for (n, ids) in parts {
            lists[n] = ids;
        }
        let mut next = BinaryHeap::new();
        for (n, ids) in lists.iter().enumerate() {
            if let Some(&id) = ids.first() {
                next.push(Reverse((self.runs[n].index.key(id)?, n, 0)));
            }
        }
        if let Some(k) = delta.get(delta_start) {
            next.push(Reverse((k.as_ref().clone(), self.runs.len(), delta_start)));
        }
        while let Some(Reverse((key, n, slot))) = next.pop() {
            crate::cancel::check(token)?;
            hits.push(self.hit_at(
                q.hits,
                &key,
                (n < self.runs.len()).then(|| (n, lists[n][slot])),
            )?);
            if hits.len() == q.limit {
                break;
            }
            let slot = slot + 1;
            let key = if n == self.runs.len() {
                delta.get(slot).map(|k| Ok(k.as_ref().clone()))
            } else {
                lists[n].get(slot).map(|&id| self.runs[n].index.key(id))
            };
            if let Some(key) = key {
                next.push(Reverse((key?, n, slot)));
            }
        }
        crate::cancel::check(token)?;
        Ok(Page {
            damaged_skipped: 0,
            total: if hits.len() == q.limit {
                MatchTotal::AtLeast(q.limit)
            } else {
                MatchTotal::Exact(hits.len())
            },
            sequence: self.sequence,
            hits,
        })
    }
    pub(super) fn first_delta(
        &self,
        q: &Query,
        token: Option<&CancelToken>,
        cap: Option<usize>,
    ) -> Result<Vec<Arc<Key>>> {
        let Some(token) = token else {
            if cap.is_some() {
                return self.light_matches_prefix(q, cap);
            }
            let mut keys = self.delta_matches(q)?;
            if let Some(n) = cap {
                // Owned slots are not in public key order. Cut only after sort.
                keys.sort_unstable();
                keys.truncate(n);
            }
            return Ok(keys);
        };
        let terms: Vec<_> = q.text.split_whitespace().map(crate::index::fold).collect();
        let encoded = q
            .exact
            .iter()
            .map(|(f, v)| Ok((f, serde_json::to_string(v)?)))
            .collect::<Result<Vec<_>>>()?;
        let mut out = Vec::new();
        for key in &self.shadow {
            token.check()?;
            if key.scope != q.scope || q.collection.as_ref().is_some_and(|c| c != &key.collection) {
                continue;
            }
            let logical = own_delta_key(key);
            let Some(stored) = self.get(&logical)? else {
                continue;
            };
            let doc = &stored.document;
            // The existing owned index keys exact scalars by their JSON
            // representation; the light layer uses Value equality. Preserve
            // both paths, including their existing signed-zero distinction.
            let light = self.light.contains_key(&logical);
            let mismatch = if light {
                q.exact.iter().any(|(f, v)| doc.fields.get(f) != Some(v))
            } else {
                let mut mismatch = false;
                for (field, wanted) in &encoded {
                    match doc.fields.get(*field) {
                        Some(actual) => {
                            if serde_json::to_string(actual)? != *wanted {
                                mismatch = true;
                                break;
                            }
                        }
                        None => {
                            mismatch = true;
                            break;
                        }
                    }
                }
                mismatch
            };
            if mismatch
                || q.ranges.iter().any(|r| {
                    doc.fields
                        .get(&r.field)
                        .and_then(|v| v.as_i64())
                        .is_none_or(|v| v < r.min || v > r.max)
                })
                || q.linked_to.as_ref().is_some_and(|k| !doc.links.contains(k))
            {
                continue;
            }
            let title = crate::index::fold(&doc.title);
            let text = crate::index::fold(&doc.text);
            if terms.iter().all(|t| {
                crate::index::term_in(&title, t, q.matching)
                    || crate::index::term_in(&text, t, q.matching)
            }) {
                out.push(Arc::new(logical));
                if cap.is_some_and(|n| out.len() == n) {
                    break;
                }
            }
        }
        token.check()?;
        Ok(out)
    }
    pub(super) fn first_ready(&self, token: Option<&CancelToken>) -> Result<()> {
        crate::cancel::check(token)?;
        self.healthy()?;
        self.ensure_sources()?;
        crate::cancel::check(token)
    }
    /// `search` that stops at the token's cancellation: the same paths and
    /// limits, with cooperative checks during scans and page reads.
    pub fn search_cancellable(&self, q: &Query, token: &CancelToken) -> Result<Page> {
        self.search_routed(q, Some(token))
    }

    /// Chooses the path of `search`; all paths return the same page. A
    /// derived cache found damaged during the query is marked and no longer
    /// used; the query runs again without it, so the damage never reaches
    /// the caller as a corrupt database.
    pub(super) fn search_routed(&self, q: &Query, token: Option<&CancelToken>) -> Result<Page> {
        // The values of these fields, if cached, also answer ranges over them.
        for r in &q.ranges {
            if r.field != "mtime" && self.sorted_fields.contains(&r.field) {
                for run in &self.runs {
                    self.sorted_cache(run, &r.field);
                }
            }
        }
        let damaged = || -> Vec<u8> { self.runs.iter().map(|r| r.index.damaged()).collect() };
        let dropped = || match &q.sort {
            // Every run, not up to the first.
            Sort::Field { name, .. } => {
                let runs = self.runs.iter();
                runs.filter(|r| r.index.drop_damaged_order(name)).count() != 0
            }
            Sort::Key | Sort::Relevance => false,
        };
        let mut before = damaged();
        // Documents found damaged are left out, and the query runs again. Each
        // time more of the documents around them are read, so the number of
        // repeats grows with the logarithm of the damage only.
        let skipped = || -> Vec<u32> {
            let runs = self.runs.iter();
            runs.map(|r| r.index.skipped.count()).collect()
        };
        let mut known = skipped();
        let mut radius = 16u32;
        // Each retry follows a newly marked cache, at most two per run, or
        // newly found documents: within 32 steps `radius` covers every run.
        for _ in 0..=self.runs.len() * 2 + 32 * self.runs.len() {
            match self.search_routed_once(q, token) {
                // Also a page that did not need the damaged bytes: `hits` and
                // `damaged_skipped` say the same.
                Ok(_) | Err(Error::Damaged(_)) if skipped() != known => {
                    for (run, known) in self.runs.iter().zip(&known) {
                        if run.index.skipped.count() != *known {
                            run.index.look_around(radius, token)?;
                        }
                    }
                    radius = radius.saturating_mul(2);
                    known = skipped();
                }
                Err(Error::Corrupt(_)) if dropped() || damaged() != before => before = damaged(),
                other => return self.with_skipped(other),
            }
        }
        self.with_skipped(self.search_routed_once(q, token))
    }

    fn with_skipped(&self, page: Result<Page>) -> Result<Page> {
        let mut page = page?;
        page.damaged_skipped = self.skipped_documents()?;
        Ok(page)
    }
    /// Current documents that searches leave out because a read found them
    /// damaged. One replaced or deleted since is not counted.
    pub(crate) fn skipped_documents(&self) -> Result<usize> {
        let mut count = 0;
        for (n, run) in self.runs.iter().enumerate() {
            let slots = run.index.skipped.slots();
            if slots.is_empty() {
                continue;
            }
            let mask = self.hidden_mask(n)?;
            let live = |s: &&u32| mask[**s as usize / 64] & (1 << (**s % 64)) == 0;
            count += slots.iter().filter(live).count();
        }
        Ok(count)
    }

    pub(super) fn search_routed_once(
        &self,
        q: &Query,
        token: Option<&CancelToken>,
    ) -> Result<Page> {
        match &q.sort {
            Sort::Key => {
                if q.count == Count::Fast && q.offset == 0 && (1..=FIRST_LIMIT).contains(&q.limit) {
                    // Serial first candidates, then at most 4 workers.
                    return self.search_first_mode(
                        q,
                        SearchExecution::default(),
                        Some(HYBRID_SERIAL),
                        token,
                    );
                }
                self.search_exact(q, token)
            }
            Sort::Relevance => self.search_relevance(q, token),
            Sort::Field { name, order } => {
                if q.count == Count::Exact {
                    return Err(Error::Invalid(
                        "Sort::Field counts with Count::Fast only".into(),
                    ));
                }
                if !self.sorted_fields.iter().any(|f| f == name) {
                    return Err(Error::Invalid(format!(
                        "sort field {name:?} is not in Options::sorted_fields"
                    )));
                }
                self.search_ranked(q, name, *order, token)
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn first_hybrid_for_tests(&self, q: &Query, budget: usize) -> Result<Page> {
        self.search_first_mode(q, SearchExecution::default(), Some(budget), None)
    }
    pub(crate) fn first_cancellable(
        &self,
        q: &Query,
        e: SearchExecution,
        token: &CancelToken,
    ) -> Result<Page> {
        self.search_first_mode(q, e, None, Some(token))
    }
    /// The slots of run `n` a search leaves out: hidden or found damaged.
    pub(super) fn first_mask(&self, n: usize) -> Result<Vec<u64>> {
        let mut mask = self.hidden_mask(n)?;
        for slot in self.runs[n].index.skipped.slots() {
            mask[slot as usize / 64] |= 1 << (slot % 64);
        }
        Ok(mask)
    }
    /// Whether `first_mask` is known to have no slot at all, so that a search
    /// need not make it.
    pub(super) fn hides_nothing(&self, n: usize) -> Result<bool> {
        let run = &self.runs[n];
        let newest = self.runs[self.runs.len() - 1].source.id;
        let cache = (self.mask_cache.lock())
            .map_err(|_| Error::Corrupt("visibility cache poisoned".into()))?;
        let none = cache.hides_nothing(run.source.id, newest, self.shadow.is_empty());
        Ok(none && run.index.skipped.slots().is_empty())
    }
    /// The slots of run `n` that a newer run or the active WAL hides. Only
    /// runs newer than the remembered mask are looked at.
    pub(super) fn hidden_mask(&self, n: usize) -> Result<Vec<u64>> {
        let poisoned = || Error::Corrupt("visibility cache poisoned".into());
        let run = &self.runs[n];
        let mut mask = vec![0; run.index.len().div_ceil(64)];
        let known = self
            .mask_cache
            .lock()
            .map_err(|_| poisoned())?
            .apply(run.source.id, &mut mask);
        let next = known
            .and_then(|(through, _)| self.runs[n..].iter().position(|r| r.source.id == through))
            .map(|at| n + at + 1);
        if next.is_none() {
            mask.fill(0);
        }
        let newer = &self.runs[next.unwrap_or(n + 1)..];
        for later in newer {
            run.index.hide_keys(&later.index, &mut mask)?;
        }
        if next.is_none() || !newer.is_empty() {
            let through = self.runs[self.runs.len() - 1].source.id;
            self.mask_cache.lock().map_err(|_| poisoned())?.remember(
                run.source.id,
                through,
                false,
                &mask,
            );
        }
        if !known.is_some_and(|(_, shadow)| shadow) {
            for key in &self.shadow {
                if let Some(id) = run.index.find(key)? {
                    mask[id as usize / 64] |= 1u64 << (id % 64);
                }
            }
        }
        Ok(mask)
    }
    /// First N in key order, offset0 and limit1..200. No exact-total tail scan.
    pub(crate) fn first_with_execution(&self, q: &Query, e: SearchExecution) -> Result<Page> {
        self.search_first_mode(q, e, None, None)
    }
    fn search_first_mode(
        &self,
        q: &Query,
        e: SearchExecution,
        mut hybrid: Option<usize>,
        token: Option<&CancelToken>,
    ) -> Result<Page> {
        validate(q, e, true)?;
        if hybrid.is_some_and(|n| n == 0 || n > 65536) {
            return Err(Error::Invalid("hybrid candidate budget1..65536".into()));
        }
        if hybrid.is_none() && (e.verification_workers > 1 || e.coalesce_gap_bytes != 0) {
            return self.first_parallel(q, e, token);
        }
        let _reader = self.maintenance_activity.read();
        self.first_ready(token)?;
        let delta = self.first_delta(q, token, Some(q.limit))?;
        let masks = (0..self.runs.len())
            .map(|n| {
                crate::cancel::check(token)?;
                self.first_mask(n)
            })
            .collect::<Result<Vec<_>>>()?;
        let mut budget = 8 * 1024 * 1024;
        let mut cursors = self
            .runs
            .iter()
            .zip(&masks)
            .map(|(r, m)| Candidates::new_cancellable(&r.index, q, m, &mut budget, token))
            .collect::<Result<Vec<_>>>()?;
        for cursor in &mut cursors {
            cursor.prepare_pages(&mut budget);
        }
        let mut heap = BinaryHeap::new();
        for (n, c) in cursors.iter_mut().enumerate() {
            if let Some(id) = c.next()? {
                heap.push(Reverse((c.key(id)?, n, id as usize)));
            }
        }
        if let Some(k) = delta.first() {
            heap.push(Reverse((k.as_ref().clone(), self.runs.len(), 0)));
        }
        let mut current = None;
        let mut verifier = None;
        let mut hits = Vec::with_capacity(q.limit);
        let mut verified = 0;
        #[cfg(test)]
        let mut fell_back = false;
        // The queued next candidate stays in the frontier at handoff; no ID
        // from the serial prefix is enumerated or verified again.
        while !heap.is_empty() {
            crate::cancel::check(token)?;
            if hybrid.is_some_and(|n| verified >= n) {
                let sources = heap
                    .iter()
                    .filter(|Reverse((_, n, _))| *n < self.runs.len())
                    .count();
                let ceiling = 4;
                let permits = if sources == 0 {
                    None
                } else if REFERENCE_WAIT.with(std::cell::Cell::get) {
                    Some(Permits::acquire_cancel(ceiling.min(sources), token)?)
                } else {
                    Permits::try_acquire(ceiling.min(sources), token)?
                };
                if sources == 0 || permits.is_some() {
                    return self.hybrid_finish(
                        q,
                        Frontier {
                            cursors,
                            heap,
                            delta,
                            hits,
                            verifier: current.zip(verifier),
                        },
                        token,
                        permits,
                    );
                }
                // Exactly one try. Continue this same serial frontier without
                // per-worker verifiers, buffers or tasks; never try again.
                hybrid = None;
                #[cfg(test)]
                {
                    fell_back = true;
                }
                crate::cancel::check(token)?;
            }
            let Reverse((key, n, id)) = heap.pop().unwrap();
            let matched = if n == self.runs.len() {
                true
            } else {
                if current != Some(n) {
                    verifier = Some(Verifier::new_cancellable(&self.runs[n].index, q, e, token)?);
                    current = Some(n);
                }
                verified += 1;
                let matched = verifier.as_mut().unwrap().one(id as u32)?;
                cursors[n].verified(matched)?;
                #[cfg(test)]
                if fell_back {
                    FALLBACK_STEP.with(|s| {
                        if let Some(step) = s.borrow_mut().take() {
                            step();
                        }
                    });
                }
                matched
            };
            if matched {
                hits.push(self.hit_at(
                    q.hits,
                    &key,
                    (n < self.runs.len()).then_some((n, id as u32)),
                )?);
                if hits.len() == q.limit {
                    crate::cancel::check(token)?;
                    return Ok(Page {
                        damaged_skipped: 0,
                        total: MatchTotal::AtLeast(q.limit),
                        sequence: self.sequence,
                        hits,
                    });
                }
            }
            if n == self.runs.len() {
                if let Some(k) = delta.get(id + 1) {
                    heap.push(Reverse((k.as_ref().clone(), n, id + 1)));
                }
            } else if let Some(next) = cursors[n].next()? {
                heap.push(Reverse((cursors[n].key(next)?, n, next as usize)));
            }
        }
        crate::cancel::check(token)?;
        Ok(Page {
            damaged_skipped: 0,
            total: MatchTotal::Exact(hits.len()),
            sequence: self.sequence,
            hits,
        })
    }

    fn first_parallel(
        &self,
        q: &Query,
        e: SearchExecution,
        token: Option<&CancelToken>,
    ) -> Result<Page> {
        let (_, hits) = self.execute_prefixes(q, e, Some(q.limit), token)?;
        Ok(Page {
            damaged_skipped: 0,
            total: if hits.len() == q.limit {
                MatchTotal::AtLeast(q.limit)
            } else {
                MatchTotal::Exact(hits.len())
            },
            sequence: self.sequence,
            hits,
        })
    }
    // Parallel alternative uses bounded per-source prefixes. It stops local
    // verification at N but can do more work than the serial global cursor.
    fn execute_prefixes(
        &self,
        q: &Query,
        e: SearchExecution,
        cap: Option<usize>,
        token: Option<&CancelToken>,
    ) -> Result<(usize, Vec<crate::Hit>)> {
        let _reader = self.maintenance_activity.read();
        self.first_ready(token)?;
        let permits = Permits::acquire_cancel(e.verification_workers, token)?;
        let delta = self.first_delta(q, token, cap)?;
        let masks = (0..self.runs.len())
            .map(|n| {
                crate::cancel::check(token)?;
                self.first_mask(n)
            })
            .collect::<Result<Vec<_>>>()?;
        let prefix = q.offset + q.limit;
        let work = |worker: usize| -> Result<Vec<(usize, usize, Vec<u32>)>> {
            let mut result = Vec::new();
            for n in (worker..self.runs.len()).step_by(permits.0) {
                let index = &self.runs[n].index;
                let mut budget = 512 * 1024;
                let mut cursor =
                    Candidates::new_cancellable(index, q, &masks[n], &mut budget, token)?;
                cursor.prepare_pages(&mut budget);
                let mut verifier = Verifier::new_cancellable(index, q, e, token)?;
                let mut count = 0;
                let mut ids = Vec::new();
                loop {
                    crate::cancel::check(token)?;
                    let mut batch = Vec::with_capacity(128);
                    while batch.len() < 128 {
                        if let Some(id) = cursor.next()? {
                            batch.push(id);
                        } else {
                            break;
                        }
                    }
                    if batch.is_empty() {
                        break;
                    }
                    for (&id, matched) in batch.iter().zip(verifier.batch(&batch)?) {
                        if matched {
                            count += 1;
                            if ids.len() < prefix {
                                ids.push(id);
                            }
                        }
                        if cap.is_some_and(|limit| count >= limit) {
                            break;
                        }
                    }
                    if cap.is_some_and(|limit| count >= limit) {
                        break;
                    }
                }
                result.push((n, count, ids));
            }
            Ok(result)
        };
        let partials = std::thread::scope(|scope| -> Result<Vec<(usize, usize, Vec<u32>)>> {
            let mut handles = Vec::new();
            for n in 1..permits.0 {
                let work = &work;
                handles.push(scope.spawn(move || work(n)));
            }
            let mut result = work(0)?;
            for h in handles {
                result.extend(h.join().map_err(|_| Error::Poisoned)??);
            }
            Ok(result)
        })?;
        let mut total = delta.len();
        let mut lists = vec![Vec::new(); self.runs.len()];
        for (n, count, ids) in partials {
            total += count;
            lists[n] = ids;
        }
        let mut heap = BinaryHeap::new();
        for (n, ids) in lists.iter().enumerate() {
            if let Some(id) = ids.first() {
                heap.push(Reverse((self.runs[n].index.key(*id)?, n, 0)));
            }
        }
        if let Some(k) = delta.first() {
            heap.push(Reverse((k.as_ref().clone(), self.runs.len(), 0)));
        }
        let mut hits = Vec::with_capacity(q.limit);
        let mut position = 0;
        while let Some(Reverse((key, n, slot))) = heap.pop() {
            crate::cancel::check(token)?;
            if position >= q.offset {
                hits.push(self.hit_at(
                    q.hits,
                    &key,
                    (n < self.runs.len()).then(|| (n, lists[n][slot])),
                )?);
                if hits.len() == q.limit {
                    break;
                }
            }
            position += 1;
            let next = slot + 1;
            let key = if n == self.runs.len() {
                delta.get(next).map(|k| Ok(k.as_ref().clone()))
            } else {
                lists[n].get(next).map(|id| self.runs[n].index.key(*id))
            };
            if let Some(k) = key {
                heap.push(Reverse((k?, n, next)));
            }
        }
        crate::cancel::check(token)?;
        Ok((total, hits))
    }
}

/// One ranked candidate: rank (smaller first), key, then source and slot.
type Ranked = (u64, Key, usize, u32);

/// Rank of a value: smaller first. Missing (`i64::MIN`) is last in both
/// directions; present values map to `0..u64::MAX` in the chosen direction.
fn rank(value: i64, order: crate::SortOrder) -> u64 {
    if value == i64::MIN {
        return u64::MAX;
    }
    let ordered = (value as u64) ^ (1 << 63);
    match order {
        crate::SortOrder::Desc => !ordered,
        crate::SortOrder::Asc => ordered - 1,
    }
}

/// Per-source stream of verified hits in rank order.
enum RankStream<'a> {
    /// Every verified hit of the source, already sorted.
    Sorted(std::vec::IntoIter<Ranked>),
    /// Every candidate of a run as (rank, slot), cheapest first. Slot order
    /// is key order inside a run, so (rank, slot) is (rank, key): a hit is
    /// verified and its key read only when it is the run's next.
    Slots(Box<Slots<'a>>),
    /// Walk the run's order cache; stop as soon as enough hits are merged.
    Walk(Box<Walker<'a>>),
}

/// Position in a cache's `value DESC, slot ASC` list. Descending reads it
/// forward. Ascending reads groups of equal values from the end, each group
/// forward (slot ASC), and the missing tail last.
struct Cursor<'a> {
    columns: crate::segment::order::Reader<&'a crate::segment::order::OrderIndex>,
    ascending: bool,
    /// Descending: next position. Ascending: within the current group.
    at: usize,
    group_end: usize,
    /// Ascending: the groups left end here.
    rest: usize,
    /// Ascending: start of the missing tail; emitted after every group.
    missing: usize,
    missing_done: bool,
}

impl<'a> Cursor<'a> {
    fn new(
        columns: crate::segment::order::Reader<&'a crate::segment::order::OrderIndex>,
        sort: crate::SortOrder,
    ) -> Self {
        let ascending = sort == crate::SortOrder::Asc;
        let missing = columns.present();
        Self {
            columns,
            ascending,
            at: 0,
            group_end: 0,
            rest: missing,
            missing,
            missing_done: false,
        }
    }
    /// Start of the values equal to the one before `end`. Looks near the end
    /// first: most groups are short.
    fn group_start(&mut self, end: usize) -> Result<usize> {
        let last = self.columns.slot(end - 1)?;
        let value = self.columns.value(last)?;
        // `equal` is in the group; what is before `low` is not.
        let (mut equal, mut low, mut step) = (end - 1, 0, 1);
        while equal > low {
            let at = if step == 0 {
                low + (equal - low) / 2
            } else {
                equal.saturating_sub(step).max(low)
            };
            let slot = self.columns.slot(at)?;
            if self.columns.value(slot)? == value {
                equal = at;
                step *= 2;
            } else {
                (low, step) = (at + 1, 0);
            }
        }
        Ok(equal)
    }
    /// The records of `probe` that `left` keeps, by rank.
    fn rest(
        &mut self,
        probe: &mut Candidates<'_>,
        sort: crate::SortOrder,
        left: impl Fn((u64, u32)) -> bool,
    ) -> Result<BinaryHeap<Reverse<(u64, u32)>>> {
        let mut items = Vec::new();
        while let Some(id) = probe.next()? {
            let item = (rank(self.columns.value(id)?, sort), id);
            if left(item) {
                items.push(Reverse(item));
            }
        }
        Ok(BinaryHeap::from(items))
    }
    /// Passes over at most `most` records without a bit in `bits`; how many.
    fn skip(&mut self, most: usize, bits: &[u64]) -> Result<usize> {
        let end = if self.ascending {
            self.group_end
        } else {
            self.columns.len()
        };
        let most = most.min(end - self.at.min(end));
        let passed = self.columns.without(self.at, most, bits)?;
        self.at += passed;
        Ok(passed)
    }
    fn next(&mut self) -> Result<Option<u32>> {
        if !self.ascending {
            if self.at == self.columns.len() {
                return Ok(None);
            }
            self.at += 1;
            return self.columns.slot(self.at - 1).map(Some);
        }
        loop {
            if self.at < self.group_end {
                self.at += 1;
                return self.columns.slot(self.at - 1).map(Some);
            }
            if self.rest > 0 {
                let start = self.group_start(self.rest)?;
                (self.at, self.group_end, self.rest) = (start, self.rest, start);
                continue;
            }
            if !self.missing_done {
                self.missing_done = true;
                (self.at, self.group_end) = (self.missing, self.columns.len());
                continue;
            }
            return Ok(None);
        }
    }
}

struct Slots<'a> {
    source: usize,
    heap: BinaryHeap<Reverse<(u64, u32)>>,
    cursor: Candidates<'a>,
    verifier: Verifier<'a>,
}

struct Walker<'a> {
    source: usize,
    cursor: Cursor<'a>,
    sort: crate::SortOrder,
    steps: usize,
    /// Steps after which the rest is ranked from `probe`'s own list.
    most: usize,
    probe: Candidates<'a>,
    verifier: Verifier<'a>,
}

impl RankStream<'_> {
    fn next(&mut self, token: Option<&CancelToken>) -> Result<Option<Ranked>> {
        let mut rest = None;
        match self {
            Self::Sorted(items) => return Ok(items.next()),
            Self::Slots(slots) => {
                let Slots {
                    source,
                    heap,
                    cursor,
                    verifier,
                } = slots.as_mut();
                while let Some(Reverse((rank, id))) = heap.pop() {
                    if !verifier.one(id)? {
                        continue;
                    }
                    return Ok(Some((rank, cursor.key(id)?, *source, id)));
                }
                return Ok(None);
            }
            Self::Walk(walker) => {
                let Walker {
                    source,
                    cursor,
                    sort,
                    steps,
                    most,
                    probe,
                    verifier,
                } = walker.as_mut();
                loop {
                    // Most records of a long walk are not in the word's list.
                    if let Some(bits) = probe.bits() {
                        let passed = cursor.skip(most.saturating_sub(*steps), bits)?;
                        *steps += passed;
                        if passed > 64 {
                            crate::cancel::check(token)?;
                        }
                    }
                    let Some(id) = cursor.next()? else {
                        break;
                    };
                    *steps += 1;
                    if (*steps).is_multiple_of(64) {
                        crate::cancel::check(token)?;
                    }
                    if *steps > *most {
                        // The matches are far down the order.
                        let from = (rank(cursor.columns.value(id)?, *sort), id);
                        rest = Some(cursor.rest(probe, *sort, |item| item >= from)?);
                        break;
                    }
                    if !probe.included(id)? {
                        continue;
                    }
                    if !verifier.one(id)? {
                        if probe.verified(false)? {
                            // The rest of the walk, from the dictionary.
                            let at = (rank(cursor.columns.value(id)?, *sort), id);
                            rest = Some(cursor.rest(probe, *sort, |item| item > at)?);
                            break;
                        }
                        continue;
                    }
                    let key = probe.key(id)?;
                    let value = cursor.columns.value(id)?;
                    return Ok(Some((rank(value, *sort), key, *source, id)));
                }
            }
        }
        let Some(heap) = rest else {
            return Ok(None);
        };
        let Self::Walk(walker) = std::mem::replace(self, Self::Sorted(Vec::new().into_iter()))
        else {
            return Ok(None);
        };
        *self = Self::Slots(Box::new(Slots {
            source: walker.source,
            heap,
            cursor: walker.probe,
            verifier: walker.verifier,
        }));
        self.next(token)
    }
}

impl Database {
    /// Ranked first page by an integer field, ties by key; documents
    /// without an integer value come last. Offset 0, limit 1..200, same
    /// matching and visibility as the key-order first page. Runs with the
    /// field's order cache stop after enough hits; runs without it (not yet
    /// built) are ranked exhaustively. `mtime` uses the SWORD001 cache.
    fn search_ranked(
        &self,
        q: &Query,
        field: &str,
        sort: crate::SortOrder,
        token: Option<&CancelToken>,
    ) -> Result<Page> {
        validate(q, SearchExecution::default(), true)?;
        if field.is_empty() || field.len() > crate::segment::order::MAX_FIELD {
            return Err(Error::Invalid("sort field must be 1..256 bytes".into()));
        }
        let _reader = self.maintenance_activity.read();
        self.first_ready(token)?;
        let masks = (0..self.runs.len())
            .map(|n| {
                crate::cancel::check(token)?;
                self.first_mask(n)
            })
            .collect::<Result<Vec<_>>>()?;
        let mtime = field == "mtime";
        // Field caches live in each run's handle; hold them for the query.
        let caches: Vec<Option<Arc<crate::segment::order::OrderIndex>>> = if mtime {
            vec![None; self.runs.len()]
        } else {
            self.runs
                .iter()
                .map(|run| self.sorted_cache(run, field))
                .collect()
        };
        let mut streams = Vec::with_capacity(self.runs.len() + 1);
        for (n, run) in self.runs.iter().enumerate() {
            crate::cancel::check(token)?;
            let index = &run.index;
            let mut budget = 512 * 1024;
            let columns = if mtime {
                index.order_columns()?
            } else {
                // Checked when the cache was loaded.
                caches[n].as_ref().map(|c| c.reader()).transpose()?
            };
            let mut probe = Candidates::new_probe(index, q, &masks[n], &mut budget, token)?;
            let mut verifier = Verifier::new_probe(index, q, SearchExecution::default(), token)?;
            // A dictionary answer with many records fills the page near the
            // start of the order: walk it instead of ranking every record.
            let most = match (&columns, probe.word_mode()) {
                (Some(c), true) => {
                    let runs = self.runs.len();
                    probe.dense(q.limit, runs, |n| c.ranking_steps(n), &mut budget)
                }
                _ => Some(usize::MAX),
            };
            match (columns, most) {
                (Some(c), Some(most)) => {
                    probe.prepare_pages(&mut budget);
                    streams.push(RankStream::Walk(Box::new(Walker {
                        source: n,
                        cursor: Cursor::new(c, sort),
                        sort,
                        steps: 0,
                        most,
                        probe,
                        verifier,
                    })));
                }
                (columns, _) => {
                    // Exact dictionary set, or no order cache: rank every hit.
                    let mut cursor = if probe.word_mode() {
                        probe
                    } else {
                        Candidates::new_cancellable(index, q, &masks[n], &mut budget, token)?
                    };
                    cursor.prepare_pages(&mut budget);
                    if let Some(mut c) = columns {
                        // Values from the cache: no document is read here;
                        // hits are verified and keyed only as they are merged.
                        let mut items = Vec::new();
                        let mut steps = 0usize;
                        while let Some(id) = cursor.next()? {
                            steps += 1;
                            if steps.is_multiple_of(1024) {
                                crate::cancel::check(token)?;
                            }
                            items.push(Reverse((rank(c.value(id)?, sort), id)));
                        }
                        streams.push(RankStream::Slots(Box::new(Slots {
                            source: n,
                            heap: BinaryHeap::from(items),
                            cursor,
                            verifier,
                        })));
                        continue;
                    }
                    let mut items = Vec::new();
                    while let Some(id) = cursor.next()? {
                        crate::cancel::check(token)?;
                        if !verifier.one(id)? {
                            cursor.verified(false)?;
                            continue;
                        }
                        let value = crate::segment::order::field_value(
                            &index.read_selected_document(id)?.document.fields,
                            field,
                        );
                        items.push((rank(value, sort), cursor.key(id)?, n, id));
                    }
                    items.sort_unstable();
                    streams.push(RankStream::Sorted(items.into_iter()));
                }
            }
        }
        let delta = self.runs.len();
        let mut items = Vec::new();
        for key in self.first_delta(q, token, None)? {
            crate::cancel::check(token)?;
            let key = key.as_ref().clone();
            let fields = self
                .get_fields(&key)?
                .ok_or_else(|| Error::Corrupt("missing delta hit".into()))?;
            let value = crate::segment::order::field_value(&fields, field);
            items.push((rank(value, sort), key, delta, 0));
        }
        items.sort_unstable();
        streams.push(RankStream::Sorted(items.into_iter()));

        let mut heap = BinaryHeap::new();
        for (n, stream) in streams.iter_mut().enumerate() {
            if let Some(item) = stream.next(token)? {
                heap.push(Reverse((item, n)));
            }
        }
        let mut hits = Vec::with_capacity(q.limit);
        while let Some(Reverse(((_, key, source, id), n))) = heap.pop() {
            crate::cancel::check(token)?;
            hits.push(self.hit_at(q.hits, &key, (source != delta).then_some((source, id)))?);
            if hits.len() == q.limit {
                return Ok(Page {
                    damaged_skipped: 0,
                    total: MatchTotal::AtLeast(q.limit),
                    sequence: self.sequence,
                    hits,
                });
            }
            if let Some(item) = streams[n].next(token)? {
                heap.push(Reverse((item, n)));
            }
        }
        Ok(Page {
            damaged_skipped: 0,
            total: MatchTotal::Exact(hits.len()),
            sequence: self.sequence,
            hits,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Guard};
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "fdb-first-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn put(id: usize, text: &str) -> Mutation {
        let mut fields = BTreeMap::new();
        fields.insert("n".into(), serde_json::json!(id % 3));
        Mutation::Put {
            document: Document {
                key: Key::new("shared", "texts", &format!("{id:05}")),
                title: String::new(),
                text: text.into(),
                fields,
                links: vec![Key::new("shared", "targets", "anchor")],
            },
            guard: Guard::Any,
        }
    }
    /// The internal paths these tests cover, under their former names.
    trait Paths {
        fn db(&self) -> &Database;
        fn search_first(&self, q: &Query) -> Result<Page> {
            self.db()
                .first_with_execution(q, SearchExecution::default())
        }
        fn search_first_with_execution(&self, q: &Query, e: SearchExecution) -> Result<Page> {
            self.db().first_with_execution(q, e)
        }
        fn search_first_hybrid(&self, q: &Query, budget: usize) -> Result<Page> {
            self.db()
                .search_first_mode(q, SearchExecution::default(), Some(budget), None)
        }
        fn search_first_hybrid_cancellable(
            &self,
            q: &Query,
            budget: usize,
            token: &CancelToken,
        ) -> Result<Page> {
            self.db()
                .search_first_mode(q, SearchExecution::default(), Some(budget), Some(token))
        }
        fn search_first_cancellable(
            &self,
            q: &Query,
            e: SearchExecution,
            token: &CancelToken,
        ) -> Result<Page> {
            self.db().first_cancellable(q, e, token)
        }
        fn search_exact_cancellable(&self, q: &Query, token: &CancelToken) -> Result<Page> {
            self.db().search_exact(q, Some(token))
        }
        fn exact(&self, q: &Query) -> Result<Page> {
            self.db().search_exact(q, None)
        }
    }
    impl Paths for Database {
        fn db(&self) -> &Database {
            self
        }
    }
    impl Paths for crate::Snapshot {
        fn db(&self) -> &Database {
            self.view()
        }
    }
    fn compare(db: &Database, q: &Query) {
        let exact = db.exact(q).unwrap();
        for n in [1, 10, 50, 200] {
            let mut query = q.clone();
            query.limit = n;
            let expected = db.exact(&query).unwrap();
            for budget in [1, 20, 200] {
                let page = db.search_first_hybrid(&query, budget).unwrap();
                assert_eq!(page.hits, expected.hits);
                assert_eq!(page.sequence, expected.sequence);
                let token = CancelToken::new();
                assert_eq!(
                    db.search_first_hybrid_cancellable(&query, budget, &token)
                        .unwrap()
                        .hits,
                    expected.hits
                );
            }
            for e in [
                SearchExecution::default(),
                SearchExecution {
                    verification_workers: 2,
                    ..Default::default()
                },
                SearchExecution {
                    verification_workers: 4,
                    ..Default::default()
                },
                SearchExecution {
                    coalesce_gap_bytes: 8192,
                    ..Default::default()
                },
                SearchExecution {
                    verification_workers: 4,
                    coalesce_gap_bytes: 8192,
                    reuse_validated_source_crc: true,
                },
            ] {
                let first = db.search_first_with_execution(&query, e).unwrap();
                let token = CancelToken::new();
                assert_eq!(
                    db.search_first_cancellable(&query, e, &token).unwrap().hits,
                    expected.hits
                );
                assert_eq!(
                    db.search_exact_cancellable(&query, &token).unwrap().total,
                    expected.total
                );
                assert_eq!(
                    serde_json::to_value(&first.hits).unwrap(),
                    serde_json::to_value(&expected.hits).unwrap()
                );
                assert_eq!(first.sequence, expected.sequence);
                assert_eq!(
                    first.total,
                    if expected.total.count() >= n {
                        MatchTotal::AtLeast(n)
                    } else {
                        MatchTotal::Exact(expected.total.count())
                    }
                );
            }
        }
        assert_eq!(exact.sequence, db.sequence);
    }
    #[test]
    fn capped_exact_delta_ranges_links_and_snapshot_keep_one_epoch_and_key_order() {
        let t = Temp::new();
        let mut db = Database::open(&t.0).unwrap();
        for bucket in 0..3 {
            db.commit(
                (0..60)
                    .filter(|n| n % 3 == bucket)
                    .map(|n| put(n, "needle fox tail"))
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            db.flush().unwrap();
        }
        let reader = db.snapshot_reader().unwrap();
        let old = reader.acquire().unwrap();
        db.set_streamed_wal_layer(true).unwrap();
        db.commit([
            Ok(Mutation::Delete {
                key: Key::new("shared", "texts", "00000"),
                guard: Guard::Any,
            }),
            Ok(put(4, "new_only secret")),
            Ok(put(61, "needle fox tail")),
        ])
        .unwrap();
        let mut q = Query::new("shared");
        q.collection = Some("texts".into());
        q.text = "needle fox".into();
        compare(&db, &q);
        q.ranges.push(crate::Range {
            field: "n".into(),
            min: 0,
            max: 1,
        });
        q.linked_to = Some(Key::new("shared", "targets", "anchor"));
        compare(&db, &q);
        q.ranges.clear();
        q.linked_to = None;
        q.text = "absent needle".into();
        compare(&db, &q);
        q.text = "needle fox".into();
        let before = old.exact(&q).unwrap();
        assert_eq!(before.total.count(), 60);
        assert_eq!(old.search_first(&q).unwrap().total, MatchTotal::AtLeast(50));
        db.maintain_idle().unwrap();
        assert_eq!(
            serde_json::to_value(old.search_first(&q).unwrap().hits).unwrap(),
            serde_json::to_value(before.hits).unwrap()
        );
        drop(old);
        drop(reader);
        drop(db);
        let db = Database::open(&t.0).unwrap();
        compare(&db, &q);
    }
    #[test]
    fn first_page_lower_bound_is_honest_at_exact_limit_and_rejects_pagination() {
        let t = Temp::new();
        let mut db = Database::open(&t.0).unwrap();
        db.commit(vec![put(1, "needle")]).unwrap();
        db.flush().unwrap();
        let mut q = Query::new("shared");
        q.text = "needle".into();
        q.limit = 1;
        assert_eq!(db.search_first(&q).unwrap().total, MatchTotal::AtLeast(1));
        q.offset = 1;
        assert!(db.search_first(&q).is_err());
        q.offset = 0;
        q.limit = 201;
        assert!(db.search_first(&q).is_err());
        q.limit = 50;
        assert!(
            db.search_first_with_execution(
                &q,
                SearchExecution {
                    verification_workers: 5,
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
    /// The one exact path stops at cancellation on both of its branches
    /// (grouped pages up to offset + limit 4096, direct slots above), and a
    /// cancelled scan hides every later candidate instead of verifying it.
    #[test]
    fn exact_search_stops_at_cancellation_on_grouped_and_direct_pages() {
        let t = Temp::new();
        let mut db = Database::open(&t.0).unwrap();
        db.commit((0..600).map(|n| put(n, "needle fox")).collect::<Vec<_>>())
            .unwrap();
        db.flush().unwrap();
        let cancelled = CancelToken::new();
        cancelled.cancel();
        for offset in [0, 5000] {
            let mut q = Query::new("shared");
            q.text = "needle".into();
            q.count = Count::Exact;
            q.offset = offset;
            q.limit = 50;
            assert!(matches!(
                db.search_cancellable(&q, &cancelled),
                Err(Error::Cancelled)
            ));
            let live = db.search_cancellable(&q, &CancelToken::new()).unwrap();
            assert_eq!(live.total, db.search(&q).unwrap().total);
            assert_eq!(live.hits, db.search(&q).unwrap().hits);
        }
        let hidden = crate::segment::hide_after_cancel(Some(&cancelled), |_| false);
        assert!(!(0..255).any(&hidden), "checked every 256 calls");
        assert!((0..10).all(&hidden), "hides everything once cancelled");
        let live = CancelToken::new();
        let visible = crate::segment::hide_after_cancel(Some(&live), |id| id == 7);
        assert!((0..1000).filter(|id| visible(*id)).eq([7]));
    }
    #[test]
    fn cancelled_request_is_sticky_not_poisoned_and_cancels_admission() {
        let _exclusive = EXCLUSIVE_PERMIT_TEST.lock().unwrap();
        let t = Temp::new();
        let mut db = Database::open(&t.0).unwrap();
        db.commit(vec![put(1, "needle")]).unwrap();
        db.flush().unwrap();
        let mut q = Query::new("shared");
        q.text = "needle".into();
        let token = CancelToken::new();
        let same = token.clone();
        same.cancel();
        assert!(token.is_cancelled());
        assert!(matches!(
            db.search_first_hybrid_cancellable(&q, 200, &token),
            Err(Error::Cancelled)
        ));
        assert!(matches!(
            db.search_exact_cancellable(&q, &token),
            Err(Error::Cancelled)
        ));
        assert_eq!(
            db.search_first_hybrid_cancellable(&q, 200, &CancelToken::new())
                .unwrap()
                .hits
                .len(),
            1
        );
        // acquire() grants up to the available count. Concurrent tests may
        // already own permits; hold all four before asserting admission waits.
        let mut permits = Vec::new();
        let mut held = 0;
        while held < 4 {
            let lease = Permits::acquire(4 - held).unwrap();
            held += lease.0;
            permits.push(lease);
        }
        let token = CancelToken::new();
        let worker_token = token.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            let worker = s.spawn(|| {
                tx.send(()).unwrap();
                db.search_first_cancellable(
                    &q,
                    SearchExecution {
                        verification_workers: 4,
                        ..Default::default()
                    },
                    &worker_token,
                )
            });
            rx.recv().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
            token.cancel();
            assert!(matches!(worker.join().unwrap(), Err(Error::Cancelled)));
        });
        drop(permits);
        assert_eq!(db.exact(&q).unwrap().total.count(), 1);
        db.check_integrity().unwrap();
    }
    #[test]
    fn cancellation_keeps_each_existing_delta_exact_float_semantics() {
        for light in [false, true] {
            let t = Temp::new();
            let mut db = Database::open(&t.0).unwrap();
            let mut m = put(1, "needle");
            if let Mutation::Put { document, .. } = &mut m {
                document.fields.insert("f".into(), serde_json::json!(0.0));
            }
            if light {
                db.set_streamed_wal_layer(true).unwrap();
                db.commit([Ok(m)]).unwrap();
            } else {
                db.commit(vec![m]).unwrap();
            }
            for value in [serde_json::json!(0.0), serde_json::json!(-0.0)] {
                let mut q = Query::new("shared");
                q.text = "needle".into();
                q.exact.insert("f".into(), value);
                let expected = db.exact(&q).unwrap();
                let actual = db
                    .search_exact_cancellable(&q, &CancelToken::new())
                    .unwrap();
                assert_eq!(actual.total, expected.total, "light={light}");
                assert_eq!(actual.hits, expected.hits);
                for page in [
                    db.search_first(&q).unwrap(),
                    db.search_first_hybrid_cancellable(&q, 200, &CancelToken::new())
                        .unwrap(),
                ] {
                    assert_eq!(page.hits, expected.hits, "first signed zero light={light}");
                }
            }
        }
    }
    #[test]
    fn hybrid_default_and_nested_diagnostic_rollback_are_thread_local() {
        assert!(!REFERENCE_WAIT.with(std::cell::Cell::get));
        {
            let _reference = Database::hybrid_wait_reference_for_diagnostics(true);
            assert!(REFERENCE_WAIT.with(std::cell::Cell::get));
            std::thread::spawn(|| assert!(!REFERENCE_WAIT.with(std::cell::Cell::get)))
                .join()
                .unwrap();
            {
                let _default = Database::hybrid_wait_reference_for_diagnostics(false);
                assert!(!REFERENCE_WAIT.with(std::cell::Cell::get));
            }
            assert!(REFERENCE_WAIT.with(std::cell::Cell::get));
        }
        assert!(!REFERENCE_WAIT.with(std::cell::Cell::get));
    }
    #[test]
    fn diagnostic_rollback_still_waits_cancels_and_returns_the_same_page() {
        let _exclusive = EXCLUSIVE_PERMIT_TEST.lock().unwrap();
        let t = Temp::new();
        // No word dictionary: the hybrid trigram path under test.
        let mut db = Database::open_with_options(
            &t.0,
            crate::Options {
                derived_indexes: false,
                ..crate::Options::default()
            },
        )
        .unwrap();
        let text = "abcdefghijklmnop";
        db.commit(
            (0..700)
                .map(|id| {
                    put(
                        id,
                        if id < 620 {
                            "abc bcd cde def efg fgh ghi hij ijk jkl klm lmn mno nop"
                        } else {
                            text
                        },
                    )
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
        db.flush().unwrap();
        let mut q = Query::new("shared");
        q.text = text.into();
        q.limit = 50;
        let expected = db.search_first_hybrid(&q, 200).unwrap();
        let mut leases = vec![];
        let mut held = 0;
        while held < 4 {
            let lease = Permits::acquire(4 - held).unwrap();
            held += lease.0;
            leases.push(lease);
        }
        let token = CancelToken::new();
        std::thread::scope(|scope| {
            let (entered, waiting) = std::sync::mpsc::channel();
            let token_ref = &token;
            let db_ref = &db;
            let q_ref = &q;
            let worker = scope.spawn(move || {
                let _reference = Database::hybrid_wait_reference_for_diagnostics(true);
                WAIT_STEP
                    .with(|s| *s.borrow_mut() = Some(Box::new(move || entered.send(()).unwrap())));
                db_ref.search_first_hybrid_cancellable(q_ref, 200, token_ref)
            });
            waiting
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            token.cancel();
            assert!(matches!(worker.join().unwrap(), Err(Error::Cancelled)));
        });
        std::thread::scope(|scope| {
            let (entered, waiting) = std::sync::mpsc::channel();
            let db_ref = &db;
            let q_ref = &q;
            let worker = scope.spawn(move || {
                let _reference = Database::hybrid_wait_reference_for_diagnostics(true);
                WAIT_STEP
                    .with(|s| *s.borrow_mut() = Some(Box::new(move || entered.send(()).unwrap())));
                db_ref.search_first_hybrid(q_ref, 200)
            });
            waiting
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            drop(leases);
            let got = worker.join().unwrap().unwrap();
            assert_eq!(
                (got.hits, got.total, got.sequence),
                (expected.hits, expected.total, expected.sequence)
            );
        });
        assert!(!REFERENCE_WAIT.with(std::cell::Cell::get));
        db.check_integrity().unwrap();
    }
    #[test]
    fn handoff_try_is_nonblocking_on_mutex_and_preserves_cancel() {
        let held = WORKERS.lock().unwrap();
        assert!(Permits::try_acquire(1, None).unwrap().is_none());
        let token = CancelToken::new();
        token.cancel();
        assert!(matches!(
            Permits::try_acquire(1, Some(&token)),
            Err(Error::Cancelled)
        ));
        drop(held);
    }
    #[test]
    fn exhausted_hybrid_continues_same_frontier_with_no_permit_or_new_worker() {
        let _exclusive = EXCLUSIVE_PERMIT_TEST.lock().unwrap();
        assert!(!REFERENCE_WAIT.with(std::cell::Cell::get));
        let t = Temp::new();
        // No word dictionary: the hybrid trigram path under test.
        let mut db = Database::open_with_options(
            &t.0,
            crate::Options {
                derived_indexes: false,
                ..crate::Options::default()
            },
        )
        .unwrap();
        let word = "abcdefghijklmnop";
        let false_positive = "abc bcd cde def efg fgh ghi hij ijk jkl klm lmn mno nop";
        db.commit(
            (0..700)
                .map(|n| put(n, if n < 620 { false_positive } else { word }))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        db.flush().unwrap();
        let reader = db.snapshot_reader().unwrap();
        let old = reader.acquire().unwrap();
        db.set_streamed_wal_layer(true).unwrap();
        db.commit([
            Ok(put(7, word)),
            Ok(Mutation::Delete {
                key: Key::new("shared", "texts", "00650"),
                guard: Guard::Any,
            }),
        ])
        .unwrap();
        let mut q = Query::new("shared");
        q.text = word.into();
        let mut expected = vec![];
        for limit in [50, 200] {
            q.limit = limit;
            expected.push(db.search_first(&q).unwrap());
        }
        let old_expected = old.search_first(&q).unwrap();
        let mut leases = vec![];
        let mut held = 0;
        while held < 4 {
            let p = Permits::acquire(4 - held).unwrap();
            held += p.0;
            leases.push(p);
        }
        for (limit, wanted) in [50, 200].into_iter().zip(expected) {
            q.limit = limit;
            let progressed = std::rc::Rc::new(std::cell::Cell::new(false));
            let check = progressed.clone();
            FALLBACK_STEP.with(|s| *s.borrow_mut() = Some(Box::new(move || check.set(true))));
            let got = db
                .search_first_hybrid_cancellable(&q, 200, &CancelToken::new())
                .unwrap();
            assert!(progressed.get());
            assert_eq!(
                (got.hits, got.total, got.sequence),
                (wanted.hits, wanted.total, wanted.sequence)
            );
            assert_eq!(*WORKERS.lock().unwrap(), 0);
        }
        let token = CancelToken::new();
        let cancel = token.clone();
        FALLBACK_STEP.with(|s| *s.borrow_mut() = Some(Box::new(move || cancel.cancel())));
        assert!(matches!(
            db.search_first_hybrid_cancellable(&q, 200, &token),
            Err(Error::Cancelled)
        ));
        assert_eq!(*WORKERS.lock().unwrap(), 0);
        let got = old.search_first_hybrid(&q, 200).unwrap();
        assert_eq!(
            (got.hits, got.total, got.sequence),
            (old_expected.hits, old_expected.total, old_expected.sequence)
        );
        drop(leases);
        db.check_integrity().unwrap();
    }
    #[test]
    fn delta_prefix_caps_only_first_pages_and_preserves_full_shadow_and_old_snapshot() {
        for light in [false, true] {
            let t = Temp::new();
            let mut db = Database::open(&t.0).unwrap();
            db.commit(
                (0..160)
                    .map(|id| put(id, "needle oldonly"))
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            db.flush().unwrap();
            let reader = db.snapshot_reader().unwrap();
            let old = reader.acquire().unwrap();
            let mut changes: Vec<_> = (80..240)
                .rev()
                .map(|id| put(id, "needle freshonly"))
                .collect();
            changes.extend((0..10).map(|id| Mutation::Delete {
                key: Key::new("shared", "texts", &format!("{id:05}")),
                guard: Guard::Any,
            }));
            if light {
                db.set_streamed_wal_layer(true).unwrap();
                db.commit(changes.into_iter().map(Ok)).unwrap();
            } else {
                db.commit(changes).unwrap();
            }
            for text in ["needle", "oldonly", "freshonly", "absent"] {
                let mut q = Query::new("shared");
                q.text = text.into();
                compare(&db, &q);
                assert_eq!(
                    db.first_delta(&q, None, Some(50)).unwrap(),
                    db.first_delta(&q, None, None)
                        .unwrap()
                        .into_iter()
                        .take(50)
                        .collect::<Vec<_>>()
                );
                assert_eq!(
                    db.search_first(&q).unwrap().sequence,
                    reader.acquire().unwrap().sequence()
                );
            }
            let mut q = Query::new("shared");
            q.text = "oldonly".into();
            assert_eq!(db.exact(&q).unwrap().total.count(), 70);
            assert_eq!(old.exact(&q).unwrap().total.count(), 160);
            assert!(matches!(
                db.search_first_hybrid_cancellable(&q, 200, &{
                    let t = CancelToken::new();
                    t.cancel();
                    t
                }),
                Err(Error::Cancelled)
            ));
        }
    }
    #[test]
    fn capped_selected_wal_payload_still_checks_crc() {
        use std::io::{Read, Seek, SeekFrom, Write};
        let t = Temp::new();
        let mut db = Database::open(&t.0).unwrap();
        db.set_streamed_wal_layer(true).unwrap();
        db.commit((0..80).map(|n| Ok(put(n, "needle")))).unwrap();
        let location = db.light.values().next().unwrap().location;
        let mut file = crate::durable::OpenOptions::new()
            .read(true)
            .write(true)
            .open(manifest::path(&t.0, db.active.id, "fdb"))
            .unwrap();
        file.seek(SeekFrom::Start(location.offset)).unwrap();
        let mut byte = [0];
        file.read_exact(&mut byte).unwrap();
        byte[0] ^= 1;
        file.seek(SeekFrom::Start(location.offset)).unwrap();
        file.write_all(&byte).unwrap();
        file.sync_all().unwrap();
        let mut q = Query::new("shared");
        q.text = "needle".into();
        assert!(matches!(db.search_first(&q), Err(Error::Corrupt(_))));
        assert!(matches!(
            db.search_first_hybrid_cancellable(&q, 200, &CancelToken::new()),
            Err(Error::Corrupt(_))
        ));
    }

    fn order_binding(slots: usize) -> crate::segment::words::Binding {
        crate::segment::words::Binding {
            run: 1,
            end: 2,
            checksum: 3,
            sequence: 4,
            slots: slots as u64,
        }
    }
    fn walk(order: &crate::segment::order::OrderIndex, sort: crate::SortOrder) -> Result<Vec<u32>> {
        let mut cursor = Cursor::new(order.reader()?, sort);
        let mut out = Vec::new();
        while let Some(id) = cursor.next()? {
            // As the ranked walk does for every hit.
            cursor.columns.value(id)?;
            out.push(id);
        }
        Ok(out)
    }

    /// Order files of many pages, read a few pages at a time: both directions
    /// equal a plain sort, with groups of equal values from one slot to many
    /// pages, missing values and deleted slots, from a file and from memory.
    #[test]
    fn order_files_read_by_pages_equal_a_plain_sort() {
        use crate::segment::order::OrderIndex;
        let t = Temp::new();
        // (slots, different values, one missing value in, one deleted in)
        for (case, &(slots, different, missing, deleted)) in [
            (1usize, 1u64, 9u64, 9u64),
            (511, 40, 7, 5),
            (513, 1 << 40, 7, 5),
            (9_000, 1, 1 << 60, 1 << 60),
            (9_000, 3, 4, 50),
            (9_001, 700, 1 << 60, 3),
            (9_002, 1 << 40, 3, 1 << 60),
            (5_000, 5, 1, 9),
            (5_000, 5, 5, 1),
            // Too many slots to keep the values in memory.
            (70_001, 1 << 40, 9, 50),
        ]
        .iter()
        .enumerate()
        {
            let mut x = 88172645463325252u64 + case as u64;
            let mut random = |n: u64| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x % n
            };
            let mut values = vec![i64::MIN; slots];
            let mut live = Vec::new();
            for (slot, value) in values.iter_mut().enumerate() {
                if random(deleted) == 0 {
                    continue;
                }
                live.push(slot as u32);
                if random(missing) != 0 {
                    *value = random(different) as i64 - different as i64 / 2;
                }
            }
            let path = t.0.join(format!("run-{case}.order.idx"));
            let binding = order_binding(slots);
            crate::segment::order::write(&path, binding, values.clone(), live.clone()).unwrap();
            let file = OrderIndex::load(&path, binding).unwrap();
            let memory = OrderIndex::from_columns(values.clone(), live.clone());
            for sort in [crate::SortOrder::Desc, crate::SortOrder::Asc] {
                let mut want = live.clone();
                want.sort_by_key(|&s| (rank(values[s as usize], sort), s));
                assert_eq!(walk(&file, sort).unwrap(), want, "case {case} {sort:?}");
                assert_eq!(walk(&memory, sort).unwrap(), want, "case {case} memory");
            }
            let mut reader = file.reader().unwrap();
            for _ in 0..500 {
                let slot = random(slots as u64) as u32;
                assert_eq!(reader.value(slot).unwrap(), values[slot as usize]);
            }
            for step in [1, 3, 130] {
                for slot in (0..slots).step_by(step) {
                    assert_eq!(reader.value(slot as u32).unwrap(), values[slot]);
                }
            }
        }
    }

    /// The order is not kept in memory, nor are the values of a large file, so
    /// a file changed after its check is read again: that is an error, never
    /// another order.
    #[test]
    fn an_order_file_changed_after_its_check_is_never_used() {
        use crate::segment::order::OrderIndex;
        let t = Temp::new();
        for (slots, step) in [(6_000usize, 3_001), (70_000, 90_001)] {
            let path = t.0.join("run-1.order.idx");
            let values: Vec<i64> = (0..slots as i64).map(|n| n * 7919 % 1000).collect();
            let binding = order_binding(slots);
            let live = (0..slots as u32).collect();
            crate::segment::order::write(&path, binding, values.clone(), live).unwrap();
            let good = fs::read(&path).unwrap();
            let sort = crate::SortOrder::Asc;
            let want = walk(&OrderIndex::load(&path, binding).unwrap(), sort).unwrap();
            for at in (96..good.len()).step_by(step).chain([good.len() - 1]) {
                let order = OrderIndex::load(&path, binding).unwrap();
                order.check().unwrap();
                let mut bad = good.clone();
                bad[at] ^= 1;
                fs::write(&path, &bad).unwrap();
                for sort in [sort, crate::SortOrder::Desc] {
                    let got = walk(&order, sort);
                    assert!(matches!(got, Err(Error::Corrupt(_))), "byte {at} {sort:?}");
                }
                // Slot after slot, where several pages are read at once.
                let got: Result<Vec<i64>> = (order.reader())
                    .and_then(|mut reader| (0..slots as u32).map(|s| reader.value(s)).collect());
                // Damage just behind the values may be read along with them.
                if let Ok(got) = got {
                    assert!(at >= 96 + slots * 8, "byte {at} in order");
                    assert_eq!(got, values);
                }
                assert!(order.is_damaged(), "byte {at}");
                assert!(matches!(order.verify(), Err(Error::Corrupt(_))));
                fs::write(&path, &good).unwrap();
                let order = OrderIndex::load(&path, binding).unwrap();
                assert_eq!(walk(&order, sort).unwrap(), want);
            }
        }
    }

    /// Values once kept in memory stay right when the file changes under them.
    #[test]
    fn values_kept_in_memory_do_not_follow_a_changed_file() {
        use crate::segment::order::OrderIndex;
        let t = Temp::new();
        let (slots, path) = (5_000usize, t.0.join("run-1.order.idx"));
        let values: Vec<i64> = (0..slots as i64).map(|n| n * 7919 % 1000).collect();
        let (binding, live) = (order_binding(slots), (0..slots as u32).collect());
        crate::segment::order::write(&path, binding, values.clone(), live).unwrap();
        let order = OrderIndex::load(&path, binding).unwrap();
        order.reader().unwrap();
        let mut bad = fs::read(&path).unwrap();
        bad[96 + 8 * 1_234] ^= 1;
        fs::write(&path, &bad).unwrap();
        // Parallel tests may have used up the room; then the page is refused.
        match order.reader().unwrap().value(1_234) {
            Ok(value) => assert_eq!(value, values[1_234]),
            Err(e) => assert!(matches!(e, Error::Corrupt(_)) && order.is_damaged()),
        }
    }

    /// A word's hits by date equal a plain sort where they are spread over the
    /// order, and where all are at its far end, so that a walk gives up.
    #[test]
    fn a_word_by_date_equals_a_plain_sort_wherever_its_hits_are() {
        let t = Temp::new();
        let mut db = Database::open(&t.0).unwrap();
        let mut dates = std::collections::BTreeMap::new();
        for part in 0..2u64 {
            db.commit((0..3_000).map(|n| {
                let id = part * 3_000 + n;
                let date = (id * 7919 % 6_007) as i64;
                let mut words = String::from("hepsi");
                if id % 5 == 0 {
                    words += " yaygin";
                }
                if date < 1_200 {
                    words += " eski";
                }
                if date >= 4_800 {
                    words += " yeni";
                }
                let Mutation::Put {
                    mut document,
                    guard,
                } = put(id as usize, &words)
                else {
                    unreachable!()
                };
                document.fields.insert("mtime".into(), date.into());
                dates.insert(document.key.clone(), (date, words));
                Ok(Mutation::Put { document, guard })
            }))
            .unwrap();
            db.flush().unwrap();
        }
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        for word in ["hepsi", "yaygin", "eski", "yeni"] {
            for order in [crate::SortOrder::Desc, crate::SortOrder::Asc] {
                for limit in [1, 10, 200] {
                    let mut q = Query::new("shared");
                    q.text = word.into();
                    q.limit = limit;
                    q.sort = Sort::field("mtime", order);
                    let mut want: Vec<_> = (dates.iter())
                        .filter(|(_, (_, words))| words.contains(word))
                        .map(|(key, (date, _))| (rank(*date, order), key.clone()))
                        .collect();
                    want.sort();
                    want.truncate(limit);
                    let got = db.search(&q).unwrap().hits;
                    let got: Vec<_> = got.into_iter().map(|h| h.key).collect();
                    let want: Vec<_> = want.into_iter().map(|w| w.1).collect();
                    assert_eq!(got, want, "{word} {order:?} {limit}");
                }
            }
        }
    }

    /// A search that meets such a file runs again without it: `mtime` and a
    /// listed field, both directions. Maintenance then replaces the file.
    #[test]
    fn a_search_survives_an_order_file_changed_after_its_check() {
        for field in ["mtime", "size"] {
            let t = Temp::new();
            let open = || {
                let options = crate::Options {
                    sorted_fields: vec!["mtime".into(), "size".into()],
                    ..Default::default()
                };
                Database::open_with_options(&t.0, options).unwrap()
            };
            let mut db = open();
            let batch = (0..3_000).map(|id| {
                let Mutation::Put {
                    mut document,
                    guard,
                } = put(id, "elma")
                else {
                    unreachable!()
                };
                let value = serde_json::json!(id * 7919 % 3_001);
                document.fields.insert(field.into(), value);
                Mutation::Put { document, guard }
            });
            db.commit(batch).unwrap();
            db.flush().unwrap();
            db.maintain_idle().unwrap();
            db.wait_for_derived_indexes().unwrap();
            drop(db);
            let mut db = open();
            let page = |db: &Database, order| {
                let mut q = Query::new("shared");
                q.collection = Some("texts".into());
                q.text = "elma".into();
                q.limit = 50;
                let page = db.search(&crate::model::sorted_by(&q, field, order));
                let hits = page.unwrap().hits.into_iter();
                hits.map(|h| h.key.id).collect::<Vec<_>>()
            };
            let both = |db: &Database| {
                [crate::SortOrder::Asc, crate::SortOrder::Desc].map(|order| page(db, order))
            };
            let want = both(&db);
            let suffix = match field {
                "mtime" => crate::segment::order::SUFFIX.to_owned(),
                _ => crate::segment::order::field_suffix(field),
            };
            let files = fs::read_dir(&t.0).unwrap().map(|e| e.unwrap().path());
            let files: Vec<_> = files
                .filter(|p| p.to_string_lossy().ends_with(&suffix))
                .collect();
            assert_eq!(files.len(), 1);
            let good = fs::read(&files[0]).unwrap();
            // Every page of the values and of the order.
            let mut bad = good.clone();
            for at in (200..bad.len()).step_by(1_000) {
                bad[at] ^= 1;
            }
            fs::write(&files[0], &bad).unwrap();
            assert_eq!(both(&db), want, "{field}");
            let index = &db.runs[0].index;
            assert!(!index.drop_damaged_order(field), "{field}: still in use");
            db.maintain_idle().unwrap();
            db.wait_for_derived_indexes().unwrap();
            assert_eq!(both(&db), want, "{field}");
            assert_eq!(fs::read(&files[0]).unwrap(), good, "{field}: rebuilt");
        }
    }
}
