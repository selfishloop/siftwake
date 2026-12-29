//! Resumable sorted posting intersection and bounded candidate verification.
use super::*;
use crate::SearchExecution;
use std::cmp::Reverse;

struct Seed {
    ids: PostingIds,
}
impl Seed {
    fn next(&mut self, index: &DiskIndex) -> Result<Option<u32>> {
        self.ids.next(index)
    }
}
pub(crate) struct Candidates<'a> {
    cancel: Option<&'a crate::CancelToken>,
    index: &'a DiskIndex,
    mask: &'a [u64],
    seeds: Vec<Seed>,
    heap: BinaryHeap<Reverse<(u32, usize)>>,
    groups: Vec<Vec<Posting>>,
    cached: Vec<Option<Vec<u32>>>,
    posting_pages: posting_pages::Pages,
    previous: Option<u32>,
    pub(crate) keys: KeyCursor,
    word: Option<(Vec<u32>, usize)>,
    /// What follows the slots of `word`.
    rest: Option<words::Rest>,
    /// More candidates than `budget` holds as lists: one bit per record.
    set: Option<IdSet>,
    /// Text terms the dictionary covers are answered exactly.
    word_mode: bool,
    bits: Option<Vec<u64>>,
    wide: ranges::Wide,
    late: Option<Late>,
    /// The posting group `seeds` iterate: `included` does not check it.
    seed_group: Vec<Posting>,
    /// The last record `next` returned.
    last: Option<u32>,
}
/// A substring term that is checked on each document. A broad one fills the
/// page after a few documents; a rare one would read nearly all of them. The
/// number of its words does not tell: an id-like term is inside hundreds of
/// words of one document each. So the search starts on the documents, and asks
/// the dictionary once it has read, for nothing, about as many as asking costs.
struct Late {
    term: String,
    plan: Option<words::Plan>,
    /// Documents read that did not match, and the number to act at.
    misses: u64,
    at: u64,
}
/// Misses before anything is asked.
const LATE_MISSES: u64 = 16;
/// Reading the documents list of this many words costs about one document.
const LATE_WORDS: u64 = 8;
/// Record numbers in ascending order from a bitset.
struct IdSet {
    bits: Vec<u64>,
    at: usize,
}
impl IdSet {
    fn new(records: usize) -> Self {
        Self {
            bits: vec![0; records.div_ceil(64)],
            at: 0,
        }
    }
    fn insert(&mut self, id: u32) {
        self.bits[id as usize / 64] |= 1 << (id % 64);
    }
    /// The smallest record left, removed from the set.
    fn next(&mut self) -> Option<u32> {
        while let Some(bits) = self.bits.get_mut(self.at) {
            if *bits != 0 {
                let id = self.at as u32 * 64 + bits.trailing_zeros();
                *bits &= *bits - 1;
                return Some(id);
            }
            self.at += 1;
        }
        None
    }
}
impl<'a> Candidates<'a> {
    pub(crate) fn new_cancellable(
        index: &'a DiskIndex,
        q: &Query,
        mask: &'a [u64],
        budget: &mut usize,
        cancel: Option<&'a crate::CancelToken>,
    ) -> Result<Self> {
        Self::build(index, q, mask, budget, cancel, false)
    }
    /// Membership tester for ranked pages: without a dictionary slot list, no
    /// posting becomes a seed and every group stays for `included`.
    pub(crate) fn new_probe(
        index: &'a DiskIndex,
        q: &Query,
        mask: &'a [u64],
        budget: &mut usize,
        cancel: Option<&'a crate::CancelToken>,
    ) -> Result<Self> {
        Self::build(index, q, mask, budget, cancel, true)
    }
    pub(crate) fn word_mode(&self) -> bool {
        self.word_mode
    }
    /// The steps after which to give up, when a walk in another order likely
    /// fills `limit` hits sooner than ranking every record of the dictionary
    /// answer takes. `included` then tells the answer's records from others.
    /// `ranking`: what ranking that many records costs, in steps of the walk.
    /// The page is filled from `runs` walks together: each is judged by its
    /// share of the page and one hit more, which every walk has to find.
    pub(crate) fn dense(
        &mut self,
        limit: usize,
        runs: usize,
        ranking: impl Fn(usize) -> usize,
        budget: &mut usize,
    ) -> Option<usize> {
        let count = match (&self.word, &self.set) {
            (Some((slots, 0)), _) => slots.len(),
            (None, Some(set)) => set.bits.iter().map(|b| b.count_ones() as usize).sum(),
            _ => return None,
        };
        let steps = |hits: usize| hits.saturating_mul(self.index.len()) / count.max(1);
        let (share, ranking) = (limit / runs.max(1) + 1, ranking(count));
        let bytes = self.index.len() / 8;
        if !self.word_mode
            || self.bits.is_some()
            || steps(share.min(limit)) > ranking
            || bytes > *budget
        {
            return None;
        }
        // One run may hold the whole page. A walk that finds too little costs
        // about as much again as the ranking that follows it.
        let most = (steps(limit).saturating_mul(2).saturating_add(count)).min(ranking * 2);
        *budget -= bytes;
        self.bits = Some(match (&self.word, &self.set) {
            (Some((slots, _)), _) => {
                let mut bits = vec![0u64; self.index.len().div_ceil(64)];
                for &id in slots {
                    bits[id as usize / 64] |= 1 << (id % 64);
                }
                bits
            }
            (None, Some(set)) => set.bits.clone(),
            (None, None) => return None,
        });
        Some(most)
    }
    fn build(
        index: &'a DiskIndex,
        q: &Query,
        mask: &'a [u64],
        budget: &mut usize,
        cancel: Option<&'a crate::CancelToken>,
        probe: bool,
    ) -> Result<Self> {
        crate::cancel::check(cancel)?;
        let terms = DiskIndex::query_terms(q);
        let mut groups = vec![match &q.collection {
            Some(c) => index.one(Term::Collection(q.scope.clone(), c.clone()))?,
            None => index.one(Term::Scope(q.scope.clone()))?,
        }];
        let collections = index.collections(q);
        for (field, value) in &q.exact {
            crate::cancel::check(cancel)?;
            let mut group = Vec::new();
            for c in &collections {
                group.extend(index.one(Term::Exact(
                    q.scope.clone(),
                    c.to_string(),
                    field.clone(),
                    value.to_string(),
                ))?);
            }
            groups.push(group);
        }
        if let Some(key) = &q.linked_to {
            groups.push(index.one(Term::Link(key.clone()))?);
        }
        // Terms the dictionary does not answer are verified on each candidate.
        let need = if probe {
            words::Need::Probe
        } else {
            words::Need::First
        };
        let word = index.word_filter(&terms, need, cancel, q.matching)?;
        // A count without a word list visits every match: its seed is then
        // the smallest group, a range's included.
        let mut wide = ranges::Wide::new(word.is_some());
        let lazy = word.is_some() || probe || q.count != crate::Count::Exact;
        ranges::groups(index, q, lazy.then_some(&mut wide), &mut groups)?;
        if !wide.is_empty() {
            *budget = budget.saturating_sub(index.len() / 8);
        }
        if groups.iter().any(Vec::is_empty) {
            groups = vec![vec![]];
        }
        if probe {
            // A group of every live record rules nothing out.
            groups.retain(|g| !g.iter().any(|p| p.count as usize == index.live_records));
        }
        groups.sort_by_key(|g| g.iter().map(|p| u64::from(p.count)).sum::<u64>());
        // The exact dictionary slot list replaces the posting seed; every
        // remaining group (scope/collection, fields, uncovered grams) filters it.
        let word_mode = word.is_some();
        let mut set = None;
        let mut rest = None;
        let word = match word {
            Some(w) => {
                let slots = if groups.iter().any(Vec::is_empty) {
                    Vec::new()
                } else {
                    rest = w.rest;
                    w.slots
                };
                if rest.is_some() {
                    *budget = budget.saturating_sub(slots.len() * 4);
                    Some((slots, 0usize))
                } else if slots.len().saturating_mul(4) > *budget {
                    let ids = set.insert(IdSet::new(index.len()));
                    slots.into_iter().for_each(|id| ids.insert(id));
                    *budget = budget.saturating_sub(index.len() / 8);
                    None
                } else {
                    *budget -= slots.len() * 4;
                    Some((slots, 0usize))
                }
            }
            None => None,
        };
        let late = if word_mode || q.matching != crate::Match::Substring {
            None
        } else {
            (terms.iter())
                .filter(|t| !t.is_empty() && t.chars().all(char::is_alphanumeric))
                .max_by_key(|t| t.len())
                .zip(index.word_index())
                .map(|(term, words)| Late {
                    term: term.clone(),
                    plan: None,
                    misses: 0,
                    at: LATE_MISSES.max(words.late_plan_cost(term)),
                })
        };
        let mut smallest = if word_mode || probe {
            Vec::new()
        } else {
            groups.remove(0)
        };
        // A ranked walk visits slots out of key order. The most selective group
        // becomes a bitset so most rejections need no posting page.
        let bits = if probe && !word_mode && !groups.is_empty() {
            let n = groups[0].iter().map(|p| p.count as usize).sum::<usize>();
            if n * 4 + index.len() / 8 <= *budget {
                let ids = index.read_small_group(&groups.remove(0))?;
                *budget -= n * 4 + index.len() / 8;
                let mut bits = vec![0u64; index.len().div_ceil(64)];
                for id in ids {
                    bits[id as usize / 64] |= 1 << (id % 64);
                }
                Some(bits)
            } else {
                None
            }
        } else {
            None
        };
        let seed_group = if late.is_some() {
            smallest.clone()
        } else {
            Vec::new()
        };
        if smallest.len().saturating_mul(4096) > *budget {
            // One block per posting is too much, as for a range over many
            // values: read them one after the other.
            let bits = index.group_set(&std::mem::take(&mut smallest), cancel)?;
            set = Some(IdSet { bits, at: 0 });
            *budget = budget.saturating_sub(index.len() / 8);
        }
        *budget -= smallest.len() * 4096;
        let mut seeds = Vec::new();
        let mut heap = BinaryHeap::new();
        for p in smallest {
            let mut seed = Seed {
                ids: index.posting_stream(p)?,
            };
            if let Some(id) = seed.next(index)? {
                heap.push(Reverse((id, seeds.len())));
            }
            seeds.push(seed);
        }
        let mut cached = Vec::new();
        for group in &groups {
            let n = group.iter().map(|p| p.count as usize).sum::<usize>();
            if n <= 4096 && n * 4 <= *budget && n < index.len() {
                cached.push(Some(index.read_small_group(group)?));
                *budget -= n * 4;
            } else {
                cached.push(None);
            }
        }
        Ok(Self {
            cancel,
            index,
            mask,
            seeds,
            heap,
            groups,
            cached,
            posting_pages: posting_pages::Pages::empty(),
            previous: None,
            keys: KeyCursor::default(),
            word,
            rest,
            set,
            word_mode,
            bits,
            wide,
            late,
            seed_group,
            last: None,
        })
    }
    /// Whether `id`, which the caller read last, matched. True when the rest
    /// now comes from the dictionary: `next` returns only records that hold
    /// the term, still after the last one it returned.
    pub(crate) fn verified(&mut self, matched: bool) -> Result<bool> {
        if matched {
            return Ok(false);
        }
        let Some(late) = &mut self.late else {
            return Ok(false);
        };
        late.misses += 1;
        if late.misses < late.at {
            return Ok(false);
        }
        let Some(words) = self.index.word_index() else {
            self.late = None;
            return Ok(false);
        };
        let mode = crate::Match::Substring;
        if late.plan.is_none() {
            let plan = (self.index).cache_result(DAMAGED_WORDS, words.late_plan(&late.term))?;
            let Some(plan) = plan else {
                self.late = None;
                return Ok(false);
            };
            late.at = plan.tokens.len() as u64 / LATE_WORDS;
            late.plan = Some(plan);
            if late.misses < late.at {
                return Ok(false);
            }
        }
        // More than one match in eight documents: the page fills without.
        let most = words::FIRST_PAGE_RANGE_BYTES.max(self.index.len() as u64 / 8);
        let slots = match &late.plan {
            Some(plan) => self.index.cache_result(
                DAMAGED_WORDS,
                words.slots_within(&late.term, plan, self.cancel, mode, most),
            )?,
            None => None,
        };
        self.late = None;
        let Some(slots) = slots else {
            return Ok(false);
        };
        if slots
            .last()
            .is_some_and(|&s| s as usize >= self.index.len())
        {
            self.index.mark_damaged(DAMAGED_WORDS);
            return Err(Error::Corrupt("word dictionary slot bounds".into()));
        }
        let at = (self.last).map_or(0, |last| slots.partition_point(|&s| s <= last));
        self.word = Some((slots, at));
        self.heap.clear();
        self.set = None;
        if !self.seed_group.is_empty() {
            self.groups.push(std::mem::take(&mut self.seed_group));
            self.cached.push(None);
        }
        Ok(true)
    }
    /// Adds to `mask` the records outside the group kept as bits, if any.
    pub(crate) fn restrict(&self, mask: &mut [u64]) {
        for (mask, bits) in mask.iter_mut().zip(self.bits.iter().flatten()) {
            *mask |= !bits;
        }
    }
    /// The records `included` can be true for, when they are known.
    pub(crate) fn bits(&self) -> Option<&[u64]> {
        self.bits.as_deref()
    }
    pub(crate) fn included(&mut self, id: u32) -> Result<bool> {
        // First: a long walk drops nearly every record here.
        if self
            .bits
            .as_ref()
            .is_some_and(|b| b[id as usize / 64] & (1u64 << (id % 64)) == 0)
        {
            return Ok(false);
        }
        if self.index.deleted(id) || self.masked(id) {
            return Ok(false);
        }
        for (g, cache) in self.groups.iter().zip(&self.cached) {
            if !if let Some(ids) = cache {
                ids.binary_search(&id).is_ok()
            } else {
                self.posting_pages.contains_group(self.index, g, id)?
            } {
                return Ok(false);
            }
        }
        self.wide.contains(self.index, id, self.cancel)
    }
    /// An empty mask: the caller looks at its own.
    #[inline(always)]
    fn masked(&self, id: u32) -> bool {
        !self.mask.is_empty() && self.mask[id as usize / 64] & (1u64 << (id % 64)) != 0
    }
    // Optional pages never take admission space from a later mandatory seed.
    pub(crate) fn prepare_pages(&mut self, budget: &mut usize) {
        self.posting_pages =
            posting_pages::Pages::new(&self.groups, budget, self.index.live_records);
    }
    pub(crate) fn next(&mut self) -> Result<Option<u32>> {
        let next = self.advance()?;
        self.last = next.or(self.last);
        Ok(next)
    }
    #[inline(always)]
    fn advance(&mut self) -> Result<Option<u32>> {
        crate::cancel::check(self.cancel)?;
        let mut scanned = 0usize;
        if self.word.is_some() {
            loop {
                let id = {
                    let (slots, at) = self.word.as_mut().unwrap();
                    if *at == slots.len()
                        && let Some(rest) = &mut self.rest
                    {
                        let words = (self.index.word_index())
                            .ok_or_else(|| Error::Corrupt("word dictionary dropped".into()))?;
                        let part = words.read_part(rest);
                        *slots = self.index.cache_result(DAMAGED_WORDS, part)?;
                        *at = 0;
                    }
                    let Some(&id) = slots.get(*at) else {
                        return Ok(None);
                    };
                    *at += 1;
                    id
                };
                scanned += 1;
                if scanned.is_multiple_of(64) {
                    crate::cancel::check(self.cancel)?;
                }
                if self.included(id)? {
                    return Ok(Some(id));
                }
            }
        }
        while let Some(id) = self.set.as_mut().and_then(IdSet::next) {
            scanned += 1;
            if scanned.is_multiple_of(64) {
                crate::cancel::check(self.cancel)?;
            }
            if self.included(id)? {
                return Ok(Some(id));
            }
        }
        while let Some(Reverse((id, n))) = self.heap.pop() {
            scanned += 1;
            if scanned.is_multiple_of(64) {
                crate::cancel::check(self.cancel)?;
            }
            if let Some(next) = self.seeds[n].next(self.index)? {
                self.heap.push(Reverse((next, n)));
            }
            if self.previous == Some(id) {
                continue;
            }
            self.previous = Some(id);
            if self.included(id)? {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }
    pub(crate) fn key(&mut self, id: u32) -> Result<Key> {
        self.index.snapshot_key(id, &mut self.keys)
    }
}

pub(crate) struct Verifier<'a> {
    cancel: Option<&'a crate::CancelToken>,
    index: &'a DiskIndex,
    terms: Vec<String>,
    scratch: QueryTextScratch,
    folded: BTreeMap<String, String>,
    folded_bytes: usize,
    execution: SearchExecution,
}
impl<'a> Verifier<'a> {
    pub(crate) fn new_cancellable(
        index: &'a DiskIndex,
        q: &Query,
        execution: SearchExecution,
        cancel: Option<&'a crate::CancelToken>,
    ) -> Result<Self> {
        Self::build(index, q, execution, cancel, words::Need::First)
    }
    /// For the records of `Candidates::new_probe`, which leaves more terms to
    /// the documents than `Candidates::new_cancellable`.
    pub(crate) fn new_probe(
        index: &'a DiskIndex,
        q: &Query,
        execution: SearchExecution,
        cancel: Option<&'a crate::CancelToken>,
    ) -> Result<Self> {
        Self::build(index, q, execution, cancel, words::Need::Probe)
    }
    fn build(
        index: &'a DiskIndex,
        q: &Query,
        execution: SearchExecution,
        cancel: Option<&'a crate::CancelToken>,
        need: words::Need,
    ) -> Result<Self> {
        let terms = DiskIndex::query_terms(q);
        let mut terms = index.verification_terms(q, &terms)?.into_owned();
        {
            // Candidates for the same handle, query and need proved these exactly.
            let covered = index.word_covered_terms(q, need)?;
            terms.retain(|t| !covered.contains(t));
        }
        let scratch = QueryTextScratch {
            matching: Some(q.matching),
            reuse_crc: execution.reuse_validated_source_crc
                && index.source_references
                && index.covering.permits_crc_reuse(&index.file)?,
            ..QueryTextScratch::default()
        };
        Ok(Self {
            cancel,
            index,
            terms,
            scratch,
            folded: BTreeMap::new(),
            folded_bytes: 0,
            execution,
        })
    }
    pub(crate) fn one(&mut self, id: u32) -> Result<bool> {
        crate::cancel::check(self.cancel)?;
        if let Some(t) = self.cancel {
            t.candidate();
        }
        if self.terms.is_empty() {
            return Ok(true);
        }
        if self.index.binary_payload {
            self.index.binary_matches_with_capture(
                id,
                &mut self.scratch,
                &self.terms,
                &mut self.folded,
                &mut self.folded_bytes,
                &mut |_, _, _| {},
            )
        } else {
            let doc = self.index.read_document(id)?;
            Ok(self.scratch.matches(
                &doc.document,
                &self.terms,
                &mut self.folded,
                &mut self.folded_bytes,
            ))
        }
    }
    pub(crate) fn batch(&mut self, ids: &[u32]) -> Result<Vec<bool>> {
        let mut matched = Vec::with_capacity(ids.len());
        if self.execution.coalesce_gap_bytes == 0
            || !self.index.binary_payload
            || self.terms.is_empty()
        {
            for &id in ids {
                matched.push(self.one(id)?);
            }
            return Ok(matched);
        }
        let mut at = 0;
        while at < ids.len() {
            let first = self.index.query_metadata(ids[at], &mut self.scratch)?;
            let base = first.offset;
            let mut end = base
                .checked_add(u64::from(first.len))
                .ok_or_else(|| Error::Corrupt("coalesced payload bounds".into()))?;
            let mut stop = at + 1;
            while stop < ids.len() {
                let r = self.index.query_metadata(ids[stop], &mut self.scratch)?;
                let next_end = r
                    .offset
                    .checked_add(u64::from(r.len))
                    .ok_or_else(|| Error::Corrupt("coalesced payload bounds".into()))?;
                if r.offset < end
                    || r.offset - end > self.execution.coalesce_gap_bytes as u64
                    || next_end - base > 256 * 1024
                {
                    break;
                }
                end = next_end;
                stop += 1;
            }
            if stop == at + 1 {
                self.scratch.read_window_enabled = false;
                matched.push(self.one(ids[at])?);
            } else {
                let len = usize::try_from(end - base)
                    .map_err(|_| Error::Corrupt("coalesced payload size".into()))?;
                self.scratch.payload.resize(len, 0);
                self.index
                    .read_payload_at(base, &mut self.scratch.payload)?;
                self.scratch.read_window_enabled = true;
                self.scratch.read_base = base;
                self.scratch.read_len = len;
                self.scratch.window_prefetched = false;
                self.scratch.window_used = 0;
                for &id in &ids[at..stop] {
                    matched.push(self.one(id)?);
                }
            }
            at = stop;
        }
        self.scratch.read_window_enabled = false;
        Ok(matched)
    }
}
