//! Immutable, derived disk index. Full contents and posting lists stay on disk.
//! The transaction log is authoritative; missing/corrupt segments are rebuilt.
use crate::durable::{File, OpenOptions};
use crate::format::{crc, prefix_crc};
use crate::{Error, Key, Query, Result, StoredDocument};
use handles::{Handle, RunFile};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) mod block_check;
mod checked_page;
pub(crate) mod checksum;
mod compact;
pub(crate) mod counts;
mod covering;
pub(crate) mod first;
pub(crate) mod handles;
#[allow(dead_code)]
pub(crate) mod packed_postings;
mod posting_pages;
mod short_ascii;
mod skipped;
pub(crate) use checked_page::CheckedPage;
pub(crate) use covering::SourceLease;
mod fences;
#[cfg(test)]
mod front_tests;
pub(crate) mod order;
mod posting_spool;
pub(crate) mod seal;
mod slot_lists;
mod term_pages;
pub(crate) mod words;
pub(crate) mod words_build;
pub use words::WordBuildStats;

/// Per-run outcome of the word dictionary for one query.
pub(crate) struct WordFilter {
    /// The same terms as folded strings, for verification filtering.
    pub covered_terms: Vec<String>,
    /// Sorted run slots containing every covered term (visibility not applied).
    pub slots: Vec<u32>,
    /// Slots after those, for `Need::First` only.
    pub rest: Option<words::Rest>,
}

/// Per query term: candidate dictionary tokens, or `None` for the trigram path.
type WordPlans = Vec<Option<words::Plan>>;

/// `DiskIndex::damaged` bits.
pub(crate) const DAMAGED_WORDS: u8 = 1;
pub(crate) const DAMAGED_ORDER: u8 = 2;
/// Only the gram file: its dictionary is used without it.
pub(crate) const DAMAGED_GRAMS: u8 = 4;

/// Whether the cache file at `path`, which did not load for `binding`, is a
/// damaged one: false for a missing or unreadable file, and for a sound
/// header of another run or format version. All caches start with the magic
/// and version, keep the binding at the same place and end the header with
/// its checksum.
pub(crate) fn damaged_cache(
    path: &Path,
    magic: &[u8; 8],
    version: u32,
    header: usize,
    binding: words::Binding,
) -> bool {
    let Ok((file, _)) = open_read_only(path) else {
        return false;
    };
    let Ok(size) = file.metadata().map(|m| m.len()) else {
        return false;
    };
    if size < header as u64 {
        return true;
    }
    let mut h = vec![0u8; header];
    match read_at(&file, 0, &mut h) {
        Ok(()) => {}
        Err(e) => return matches!(e, Error::Corrupt(_)),
    }
    let u32_at = |at: usize| u32::from_le_bytes(h[at..at + 4].try_into().unwrap());
    let u64_at = |at: usize| u64::from_le_bytes(h[at..at + 8].try_into().unwrap());
    if crc(&h[..header - 4]) != u32_at(header - 4) {
        return true;
    }
    &h[..8] == magic
        && u32_at(8) == version
        && u64_at(16) == binding.run
        && u64_at(24) == binding.end
        && u32_at(32) == binding.checksum
        && u64_at(40) == binding.sequence
        && u64_at(48) == binding.slots
}

impl DiskIndex {
    /// Must run before the index is placed in an `Arc`.
    pub(crate) fn set_words(&mut self, words: words::WordIndex) {
        self.words = Some(words);
    }
    /// Must run before the index is placed in an `Arc`.
    pub(crate) fn set_needs_seal(&mut self) {
        self.needs_seal = true;
    }
    pub(crate) fn needs_seal(&self) -> bool {
        self.needs_seal
    }
    /// Derived caches of this handle found damaged so far.
    pub(crate) fn damaged(&self) -> u8 {
        self.damaged.load(std::sync::atomic::Ordering::Acquire)
    }
    /// Stop using a derived cache that failed a check. Queries already
    /// running may have used it: the caller retries them (`retry_damaged`).
    pub(crate) fn mark_damaged(&self, cache: u8) {
        self.damaged
            .fetch_or(cache, std::sync::atomic::Ordering::AcqRel);
    }
    /// `result` of a use of `cache`: a corruption error marks it damaged.
    pub(crate) fn cache_result<T>(&self, cache: u8, result: Result<T>) -> Result<T> {
        if matches!(result, Err(Error::Corrupt(_))) {
            self.mark_damaged(cache);
        }
        result
    }
    pub(crate) fn word_bytes(&self) -> Option<u64> {
        self.word_index().map(|w| w.bytes)
    }
    /// The attached word dictionary, if any and not found damaged.
    pub(crate) fn word_index(&self) -> Option<&words::WordIndex> {
        if self.damaged() & DAMAGED_WORDS != 0 {
            return None;
        }
        self.words.as_ref()
    }
    pub(crate) fn build_words(
        &self,
        path: &Path,
        binding: words::Binding,
    ) -> Result<WordBuildStats> {
        words::build(self, path, binding)
    }
    /// Whether this run answers the query's eligible terms from the dictionary.
    /// Deterministic for one handle, query and `limit`, so candidate
    /// generation and verification always make the same choice.
    ///
    /// Counting every match (`limit: None`) and AND queries with two or more
    /// eligible terms always use it: trigram false positives multiply there.
    /// A first page for one eligible term uses it only when few candidate
    /// tokens remain; a broad term keeps the trigram path's early exit.
    fn word_plans(
        &self,
        terms: &[String],
        need: words::Need,
        mode: crate::Match,
    ) -> Result<Option<WordPlans>> {
        let Some(w) = self.word_index() else {
            return Ok(None);
        };
        let plans = self.cache_result(
            DAMAGED_WORDS,
            terms
                .iter()
                .map(|t| w.plan_for(t, mode))
                .collect::<Result<WordPlans>>(),
        )?;
        let eligible: Vec<&words::Plan> = plans.iter().flatten().collect();
        let use_words = match eligible.as_slice() {
            [] => false,
            // An absent gram proves an empty result without reading any list.
            many if many.iter().any(|p| p.is_empty()) => true,
            [single] if need == words::Need::First => {
                single.one_list().is_some() || single.fits_first_page()
            }
            [single] if need == words::Need::Probe => single.fits_first_page(),
            _ => true,
        };
        Ok(use_words.then_some(plans))
    }
    /// Folded query terms the dictionary answers for this query and need.
    pub(crate) fn word_covered_terms(&self, q: &Query, need: words::Need) -> Result<Vec<String>> {
        let Some(w) = self.word_index() else {
            return Ok(Vec::new());
        };
        let terms = Self::query_terms(q);
        let covered = match w.cached_decision(&terms, need, q.matching) {
            Some(covered) => covered,
            None => {
                let covered = self.word_covered(&terms, need, q.matching)?;
                w.remember_decision(&terms, need, q.matching, &covered);
                covered
            }
        };
        Ok(terms
            .into_iter()
            .zip(covered)
            .filter(|(_, c)| *c)
            .map(|(t, _)| t)
            .collect())
    }
    fn word_covered(
        &self,
        terms: &[String],
        need: words::Need,
        mode: crate::Match,
    ) -> Result<Vec<bool>> {
        Ok(match self.word_plans(terms, need, mode)? {
            Some(plans) => plans.iter().map(Option::is_some).collect(),
            None => vec![false; terms.len()],
        })
    }
    pub(crate) fn word_filter(
        &self,
        terms: &[String],
        need: words::Need,
        cancel: Option<&crate::CancelToken>,
        mode: crate::Match,
    ) -> Result<Option<WordFilter>> {
        let Some(w) = self.word_index() else {
            return Ok(None);
        };
        let Some(plans) = self.word_plans(terms, need, mode)? else {
            w.remember_decision(terms, need, mode, &vec![false; terms.len()]);
            return Ok(None);
        };
        let covered: Vec<bool> = plans.iter().map(Option::is_some).collect();
        w.remember_decision(terms, need, mode, &covered);
        let covered_terms = terms
            .iter()
            .zip(&covered)
            .filter(|(_, c)| **c)
            .map(|(t, _)| t.clone())
            .collect();
        let mut order: Vec<usize> = (0..terms.len()).filter(|&n| covered[n]).collect();
        if let (words::Need::First, &[n]) = (need, order.as_slice())
            && let Some(mut rest) = plans[n].as_ref().and_then(words::Plan::one_list)
        {
            let slots = self.cache_result(DAMAGED_WORDS, w.read_part(&mut rest))?;
            return Ok(Some(WordFilter {
                covered_terms,
                slots,
                rest: Some(rest),
            }));
        }
        order.sort_by_key(|&n| plans[n].as_ref().map_or(0, words::Plan::cost));
        let mut slots: Option<Vec<u32>> = None;
        for n in order {
            if slots.as_ref().is_some_and(Vec::is_empty) {
                break;
            }
            let found = self.cache_result(
                DAMAGED_WORDS,
                w.term_slots(&terms[n], plans[n].as_ref().unwrap(), cancel, mode),
            )?;
            slots = Some(match slots {
                None => found,
                Some(previous) => {
                    let mut out = Vec::with_capacity(previous.len().min(found.len()));
                    let (mut a, mut b) = (0, 0);
                    while a < previous.len() && b < found.len() {
                        match previous[a].cmp(&found[b]) {
                            std::cmp::Ordering::Less => a += 1,
                            std::cmp::Ordering::Greater => b += 1,
                            std::cmp::Ordering::Equal => {
                                out.push(previous[a]);
                                a += 1;
                                b += 1;
                            }
                        }
                    }
                    out
                }
            });
        }
        let slots = slots.unwrap_or_default();
        if slots.last().is_some_and(|&s| s as usize >= self.len()) {
            self.mark_damaged(DAMAGED_WORDS);
            return Err(Error::Corrupt("word dictionary slot bounds".into()));
        }
        Ok(Some(WordFilter {
            covered_terms,
            slots,
            rest: None,
        }))
    }
}
impl DiskIndex {
    /// Must run before the index is placed in an `Arc`. A cache that does
    /// not list exactly this run's live slots is ignored.
    pub(crate) fn set_order(&mut self, order: order::OrderIndex) -> bool {
        if order.live() != self.live_records as u64 {
            return false;
        }
        self.order = Some(order.into());
        true
    }
    /// The run's mtime columns when they were built in memory by its writer
    /// and no cache file backs them yet.
    pub(crate) fn order_memory_columns(&self) -> Option<&order::Columns> {
        self.order_index().and_then(|order| order.memory_columns())
    }
    fn order_index(&self) -> Option<&std::sync::Arc<order::OrderIndex>> {
        if self.damaged() & DAMAGED_ORDER != 0 {
            return None;
        }
        self.order.as_ref()
    }
    pub(crate) fn order_bytes(&self) -> Option<u64> {
        self.order_index().map(|o| o.bytes)
    }
    /// Stops using the order cache of `field` if a reader found it damaged.
    pub(crate) fn drop_damaged_order(&self, field: &str) -> bool {
        if field == "mtime" {
            let damaged = self.order_index().is_some_and(|order| order.is_damaged());
            if damaged {
                self.mark_damaged(DAMAGED_ORDER);
            }
            return damaged;
        }
        let Ok(mut map) = self.sorted.lock() else {
            return false;
        };
        let cache = map.get_mut(field);
        cache.is_some_and(|c| c.take_if(|c| c.is_damaged()).is_some())
    }
    /// The mtime columns, fully checked on first use. A damaged cache is
    /// marked and the run ranks without it.
    pub(crate) fn order_columns(&self) -> Result<Option<order::Reader<&order::OrderIndex>>> {
        let Some(order) = self.order_index() else {
            return Ok(None);
        };
        match order.reader() {
            Ok(columns) => Ok(Some(columns)),
            Err(Error::Corrupt(_)) => {
                self.mark_damaged(DAMAGED_ORDER);
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }
    /// The cached values of `field`: `mtime`, or a sorted field whose cache is
    /// loaded. `now` allows the one pass over the file that checks it.
    pub(crate) fn field_values(
        &self,
        field: &str,
        now: bool,
    ) -> Result<Option<order::Reader<std::sync::Arc<order::OrderIndex>>>> {
        let order = if field == "mtime" {
            self.order_index().cloned()
        } else {
            let map = self.sorted.lock().ok();
            map.and_then(|map| map.get(field).cloned().flatten())
        };
        let Some(order) = order.filter(|o| now || o.is_checked()) else {
            return Ok(None);
        };
        match order::OrderIndex::shared_reader(&order) {
            Ok(values) => Ok(Some(values)),
            Err(Error::Corrupt(_)) => {
                self.damaged_values(field);
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }
    /// A read of the cached values of `field` failed its check.
    fn damaged_values(&self, field: &str) {
        if field == "mtime" {
            self.mark_damaged(DAMAGED_ORDER);
        } else {
            self.forget_sorted(field);
        }
    }
    /// Background check of this run's derived caches, `blocks` steps from
    /// position `at`: word dictionary blocks, gram file blocks, then the
    /// order cache as one step. Damage is marked as a query would mark it, so
    /// maintenance rebuilds the cache before a search runs into it. Returns
    /// the next position, or None when the run is done.
    pub(crate) fn scrub(&self, mut at: u64, blocks: u64) -> Option<u64> {
        let (words, grams) = self.word_index().map_or((0, 0), |w| w.scrub_blocks());
        let end = words + grams + 1;
        for _ in 0..blocks {
            if at >= end {
                return None;
            }
            let checked = if at < words + grams {
                let Some(w) = self.word_index() else {
                    at = words + grams;
                    continue;
                };
                let (gram, n) = if at < words {
                    (false, at)
                } else {
                    (true, at - words)
                };
                self.cache_result(DAMAGED_WORDS, w.check_block(gram, n))
                    .map(|()| at + 1)
                    .or_else(|e| match e {
                        // The rest of the dictionary is rebuilt anyway.
                        Error::Corrupt(_) => Ok(words + grams),
                        e => Err(e),
                    })
            } else {
                match self.order_index().map(|order| order.verify()) {
                    Some(Err(Error::Corrupt(_))) => {
                        self.mark_damaged(DAMAGED_ORDER);
                        Ok(end)
                    }
                    Some(Err(e)) => Err(e),
                    _ => Ok(end),
                }
            };
            // An unreadable file ends this run's check; queries still see it.
            at = checked.ok()?;
        }
        (at < end).then_some(at)
    }
    /// Keep the handles of `old`, an index of the same run, for files this
    /// index had to open beside a writer handle.
    pub(crate) fn keep_write_guards(&mut self, old: &DiskIndex) -> Result<()> {
        if !self.denies_writers {
            self.write_guards.push(old.file.try_clone()?);
        }
        let shared = self.words.as_ref().is_some_and(|w| !w.denies_writers());
        if shared && let Some(w) = &old.words {
            self.write_guards.push(w.guard()?);
        }
        if !self.denies_writers || shared {
            for f in &old.write_guards {
                self.write_guards.push(f.try_clone()?);
            }
        }
        Ok(())
    }
    pub(crate) fn build_order(&self, path: &Path, binding: words::Binding) -> Result<u64> {
        order::build(self, path, binding)
    }
    /// The SWSRT001 cache of `field`, loaded and fully checked once per
    /// handle. A missing, stale or damaged cache is `None`: the caller ranks
    /// exhaustively and never sees a wrong order.
    pub(crate) fn sorted(
        &self,
        field: &str,
        path: impl FnOnce() -> std::path::PathBuf,
        binding: words::Binding,
    ) -> Option<std::sync::Arc<order::OrderIndex>> {
        let mut map = self.sorted.lock().ok()?;
        if let Some(found) = map.get(field) {
            return found.clone();
        }
        let loaded = order::OrderIndex::load_field(&path(), binding, field)
            .ok()
            .filter(|o| o.live() == self.live_records as u64 && o.check().is_ok())
            .map(std::sync::Arc::new);
        map.insert(field.to_owned(), loaded.clone());
        loaded
    }
    /// Drop the loaded cache of `field` (its files were removed).
    pub(crate) fn forget_sorted(&self, field: &str) {
        if let Ok(mut map) = self.sorted.lock() {
            map.insert(field.to_owned(), None);
        }
    }
    /// Bytes of SWSRT001 caches loaded in this handle.
    pub(crate) fn sorted_bytes(&self) -> u64 {
        self.sorted
            .lock()
            .map_or(0, |map| map.values().flatten().map(|o| o.bytes).sum())
    }
}

/// A term in bytes, for the builder's temporary lists.
pub(crate) fn encode_term(term: &Term, out: &mut Vec<u8>) -> Result<()> {
    out.clear();
    compact::write_term(out, term)
}
pub(crate) fn decode_term(bytes: &[u8]) -> Result<Term> {
    compact::Input::bytes(bytes).whole_term()
}
type PostingOutput = posting_spool::Postings;
fn posting_output(stem: &Path) -> Result<PostingOutput> {
    PostingOutput::new(stem)
}
fn push_posting(output: &mut PostingOutput, term: Term, posting: Posting) -> Result<()> {
    output.push(term, posting)
}

const MAGIC: &[u8; 8] = b"FDBSEG04";
const LEGACY_MAGIC: &[u8; 8] = b"FDBSEG03";
const FOOTER: &[u8; 8] = b"FDBEND04";
const LEGACY_FOOTER: &[u8; 8] = b"FDBEND03";
const HEADER_SIZE: u64 = 28;
const FOOTER_SIZE: u64 = 32;
const MAX_DIRECTORY: u64 = 256 * 1024 * 1024;
/// Buffers of `DiskIndex::with_fields`, for the documents of one run.
#[derive(Default)]
pub(crate) struct FieldReader {
    cursor: paged::TextCursor,
    payload: Vec<u8>,
}
#[derive(Default)]
struct QueryTextScratch {
    /// The query's term matching; `None` is `Match::Substring`.
    matching: Option<crate::Match>,
    reuse_crc: bool,
    payload: Vec<u8>,
    /// Decodes compressed payloads and lends their OFF1 form (reused).
    inflated: crate::payload::Inflater,
    record_cursor: paged::TextCursor,
    read_window_enabled: bool,
    read_base: u64,
    read_len: usize,
    window_used: usize,
    window_prefetched: bool,
    read_limit: Option<u64>,
    previous_end: Option<u64>,
    adjacent: u8,
    title: String,
    text: String,
    window: String,
    found: Vec<bool>,
    raw_probes: u8,
    raw_hits: u8,
}
impl QueryTextScratch {
    fn crc_matches(&self, bytes: &[u8], expected: u32) -> bool {
        if self.reuse_crc {
            return true;
        }
        crc(bytes) == expected
    }
    fn matches(
        &mut self,
        document: &crate::Document,
        terms: &[String],
        cache: &mut BTreeMap<String, String>,
        cached_bytes: &mut usize,
    ) -> bool {
        self.matches_text(&document.title, &document.text, terms, cache, cached_bytes)
    }
    fn matches_text(
        &mut self,
        title: &str,
        text: &str,
        terms: &[String],
        cache: &mut BTreeMap<String, String>,
        cached_bytes: &mut usize,
    ) -> bool {
        // Keep at most 128 KiB per scratch buffer between candidates. Large
        // documents may need larger temporary outputs, released on the next use.
        for buffer in [&mut self.title, &mut self.text] {
            if buffer.capacity() > 128 * 1024 {
                *buffer = String::new();
            }
        }
        let mode = self.matching.unwrap_or(crate::Match::Substring);
        if mode != crate::Match::Substring {
            // A word match needs a substring match: the substring checks and
            // their shortcuts reject most candidates without folding the
            // whole text. Only substring matches get the boundary check,
            // which needs the folded neighbours of every occurrence.
            if !self.matches_substring(title, text, terms, cache, cached_bytes) {
                return false;
            }
            crate::index::fold_into(title, &mut self.title);
            if terms
                .iter()
                .all(|t| crate::index::term_in(&self.title, t, mode))
            {
                return true;
            }
            if text.len() > 1024 {
                return self.matches_chunks_mode(text, terms, mode);
            }
            crate::index::fold_into(text, &mut self.text);
            return terms.iter().all(|t| {
                crate::index::term_in(&self.title, t, mode)
                    || crate::index::term_in(&self.text, t, mode)
            });
        }
        self.matches_substring(title, text, terms, cache, cached_bytes)
    }

    /// Word or prefix matching over folded blocks with an early exit. The
    /// window keeps the longest term plus a few characters, so every
    /// occurrence is judged once with both of its neighbours known.
    fn matches_chunks_mode(&mut self, text: &str, terms: &[String], mode: crate::Match) -> bool {
        self.found.clear();
        self.found.extend(
            terms
                .iter()
                .map(|term| crate::index::term_in(&self.title, term, mode)),
        );
        self.window.clear();
        let keep = terms.iter().map(String::len).max().unwrap_or(0) + 16;
        let mut first = 0;
        let mut first_window = true;
        while first < text.len() {
            let mut end = (first + 4096).min(text.len());
            while !text.is_char_boundary(end) {
                end += 1;
            }
            crate::index::fold_into(&text[first..end], &mut self.text);
            self.window.push_str(&self.text);
            let last = end == text.len();
            for (found, term) in self.found.iter_mut().zip(terms) {
                if !*found {
                    *found = window_match(&self.window, term, mode, first_window, last);
                }
            }
            if self.found.iter().all(|found| *found) {
                return true;
            }
            let mut discard = self.window.len().saturating_sub(keep);
            while !self.window.is_char_boundary(discard) {
                discard -= 1;
            }
            self.window.drain(..discard);
            first_window = false;
            first = end;
        }
        false
    }
    fn matches_substring(
        &mut self,
        title: &str,
        text: &str,
        terms: &[String],
        cache: &mut BTreeMap<String, String>,
        cached_bytes: &mut usize,
    ) -> bool {
        {
            crate::index::fold_into(title, &mut self.title);
        }
        if terms.iter().all(|term| self.title.contains(term)) {
            return true;
        }
        if terms.iter().all(|term| short_ascii::eligible(term)) {
            return terms
                .iter()
                .all(|term| self.title.contains(term) || short_ascii::contains(text, term));
        }
        if self.raw_probes < 8
            && text.len() > 1024
            && terms.iter().all(|term| {
                self.title.contains(term)
                    || (term.len() >= 3
                        && term
                            .bytes()
                            .all(|b| b.is_ascii() && !b.is_ascii_uppercase()))
            })
        {
            // These ASCII spellings fold exactly to the lowercase query bytes.
            // This proves only positive matches; absence still takes the normal
            // Unicode/Turkish verifier. Short terms avoid a second broad scan.
            // The caller has already checked payload CRC, schema and identity.
            let proven = {
                terms
                    .iter()
                    .all(|term| self.title.contains(term) || ascii_case_proven(text, term))
            };
            // Speculation pays only when it proves most candidates. A low
            // success rate stops extra scans for the remainder of this run's
            // query; later changes in spelling/precision also stop it.
            self.raw_probes += 1;
            self.raw_hits += u8::from(proven);
            if self.raw_probes == 8 && self.raw_hits >= 6 {
                self.raw_probes = 0;
                self.raw_hits = 0;
            }
            if proven {
                return true;
            }
        }
        if let Some(text) = cache.get(text) {
            return terms
                .iter()
                .all(|term| self.title.contains(term) || text.contains(term));
        }
        if text.len() > 1024 {
            return self.matches_chunks(text, terms);
        }
        {
            crate::index::fold_into(text, &mut self.text);
        }
        if text.len() + self.text.len() <= 256 * 1024 - *cached_bytes {
            *cached_bytes += text.len() + self.text.len();
            cache.insert(text.to_owned(), self.text.clone());
        }
        terms
            .iter()
            .all(|term| self.title.contains(term) || self.text.contains(term))
    }

    fn matches_chunks(&mut self, text: &str, terms: &[String]) -> bool {
        self.found.clear();
        self.found
            .extend(terms.iter().map(|term| self.title.contains(term)));
        self.window.clear();
        let overlap = terms
            .iter()
            .map(String::len)
            .max()
            .unwrap_or(0)
            .saturating_sub(1);
        let mut first = 0;
        while first < text.len() {
            // Preserve the small first probe for early matches. Once it fails,
            // amortize folding/window maintenance over larger bounded blocks.
            let step = if first != 0 { 4096 } else { 1024 };
            let mut end = (first + step).min(text.len());
            while !text.is_char_boundary(end) {
                end += 1;
            }
            {
                crate::index::fold_into(&text[first..end], &mut self.text);
            }
            self.window.push_str(&self.text);
            {
                for (found, term) in self.found.iter_mut().zip(terms) {
                    if !*found {
                        *found = self.window.contains(term);
                    }
                }
            }
            if self.found.iter().all(|found| *found) {
                return true;
            }
            // Preserve enough normalized bytes to detect a term spanning blocks.
            // Round backwards to a UTF-8 boundary (Unicode lowercasing can expand).
            let mut discard = self.window.len().saturating_sub(overlap);
            while !self.window.is_char_boundary(discard) {
                discard -= 1;
            }
            self.window.drain(..discard);
            first = end;
        }
        false
    }
}
/// An occurrence of `term` in a block window under `mode`, judged only when
/// both neighbours are known: not at the window start after the first block
/// (its previous character was dropped), not at the window end before the
/// last block (its next character is still to come). Such an occurrence is
/// judged in the neighbouring window instead.
fn window_match(window: &str, term: &str, mode: crate::Match, first: bool, last: bool) -> bool {
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let check_before = word(term.chars().next());
    let check_after = mode == crate::Match::Word && word(term.chars().next_back());
    crate::index::any_occurrence(window, term, |at| {
        let end = at + term.len();
        if (!first && at == 0) || (!last && end == window.len()) {
            return false;
        }
        (!check_before || !word(window[..at].chars().next_back()))
            && (!check_after || !word(window[end..].chars().next()))
    })
}

// Positive-only, allocation-free ASCII spellings. General mixed-case and
// Unicode spellings still use the canonical fold verifier. Cap only the
// speculative stack buffer, never the accepted query/document size.
fn ascii_case_proven(text: &str, term: &str) -> bool {
    let mut end = text.len().min(64 * 1024);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let text = &text[..end];
    if text.contains(term) {
        return true;
    }
    if term.len() > 128 || term.is_empty() {
        return false;
    }
    let mut spelling = [0u8; 128];
    let spelling = &mut spelling[..term.len()];
    spelling.copy_from_slice(term.as_bytes());
    spelling[0].make_ascii_uppercase();
    if text.contains(std::str::from_utf8(spelling).unwrap()) {
        return true;
    }
    spelling.make_ascii_uppercase();
    text.contains(std::str::from_utf8(spelling).unwrap())
}
#[cfg(test)]
mod query_scratch_tests {
    use super::*;
    use crate::index::fold;
    #[test]
    fn speculative_scan_budget_never_limits_match_semantics() {
        let mut scratch = QueryTextScratch::default();
        let mut cache = BTreeMap::new();
        let mut bytes = 0;
        // A failed probe budget must still allow later positives and Unicode
        // matches through the normal verifier, including a cross-budget token.
        for _ in 0..16 {
            assert!(!scratch.matches_text(
                "",
                &"x".repeat(4096),
                &["absent".into()],
                &mut cache,
                &mut bytes
            ));
        }
        for text in [
            format!("{}NeEdLe ŞİRKET", "x".repeat(65535)),
            format!("{}東京 Needle", "x".repeat(65535)),
            format!("{}Needle", "x".repeat(65533)),
        ] {
            for query in ["needle", "sirket", "東京 needle", "needle absent"] {
                let terms: Vec<_> = query.split_whitespace().map(fold).collect();
                let expected = terms.iter().all(|term| fold(&text).contains(term));
                assert_eq!(
                    scratch.matches_text("", &text, &terms, &mut cache, &mut bytes),
                    expected
                );
                let mut fresh = QueryTextScratch::default();
                assert_eq!(
                    fresh.matches_text("", &text, &terms, &mut cache, &mut bytes),
                    expected
                );
            }
        }
    }
    #[test]
    fn ascii_proof_and_unicode_fallback_match_folded_contains() {
        let mut scratch = QueryTextScratch::default();
        let mut cache = BTreeMap::new();
        let mut cached_bytes = 0;
        for first in [0, 1000, 1022, 1023, 1024, 2047] {
            for body in [
                "needle whale",
                "NEEDLE WHALE",
                "needLE WHale",
                "İĞNE ŞİRKET",
                "İneedleı WHALE",
                "東京🦀 needle\nwhale",
                "needlexxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxwhale",
                "missing",
            ] {
                let text = format!("{}{}{}", "x".repeat(first), body, "z".repeat(2200));
                for title in ["", "BAŞLIK NEEDLE", "ŞİRKET"] {
                    for query in [
                        "needle",
                        "needle whale",
                        "igne sirket",
                        "sirket whale",
                        "needle zx",
                        "whale needle whale",
                        "東京 needle",
                        "🦀 needle",
                        "ed",
                        "",
                        "i",
                        "xxxxx",
                        "needlex",
                        "needleı",
                    ] {
                        let terms: Vec<_> = query.split_whitespace().map(fold).collect();
                        let expected = terms
                            .iter()
                            .all(|term| fold(title).contains(term) || fold(&text).contains(term));
                        assert_eq!(
                            QueryTextScratch::default().matches_text(
                                title,
                                &text,
                                &terms,
                                &mut cache,
                                &mut cached_bytes
                            ),
                            expected,
                            "first={first} title={title:?} body={body:?} query={query:?}"
                        );
                    }
                }
            }
        }
        // A caller supplying an unnormalized uppercase needle cannot obtain a
        // false proof merely because the original body contains that spelling.
        assert!(!scratch.matches_text(
            "",
            &format!("{}UPPER", "x".repeat(2000)),
            &["UPPER".into()],
            &mut cache,
            &mut cached_bytes,
        ));
    }
    #[test]
    fn chunked_scan_matches_full_fold_at_utf8_and_term_boundaries() {
        let mut scratch = QueryTextScratch::default();
        for prefix in (1000..1040)
            .chain(4072..4120)
            .chain(5096..5144)
            .chain(8176..8216)
            .chain(9192..9240)
        {
            let body = format!(
                "{}İŞIK ȺΣ 🦀 QUİXOTE{}last",
                "x".repeat(prefix),
                "z".repeat(2200)
            );
            let title = "ŞARTNAME";
            for query in [
                "sartname isik",
                "ⱥσ 🦀",
                "quixote last",
                "isik missing",
                "last",
                "xisi",
                "🦀 quixote",
                "",
            ] {
                let terms: Vec<_> = query.split_whitespace().map(fold).collect();
                let expected = terms
                    .iter()
                    .all(|term| fold(title).contains(term) || fold(&body).contains(term));
                assert_eq!(
                    scratch.matches_text(title, &body, &terms, &mut BTreeMap::new(), &mut 0),
                    expected,
                    "prefix={prefix} query={query}"
                );
            }
        }
        let term = format!("{}a", "q".repeat(3000));
        for body in [format!("xx{term}zz"), format!("{}b", "q".repeat(3000))] {
            assert_eq!(
                scratch.matches_text(
                    "",
                    &body,
                    std::slice::from_ref(&term),
                    &mut BTreeMap::new(),
                    &mut 0
                ),
                body.contains(&term)
            );
        }
        assert!(scratch.window.capacity() <= 8192);
    }
    #[test]
    fn cached_body_never_reuses_title_and_oversize_text_does_not_escape_budget() {
        let mut scratch = QueryTextScratch::default();
        let mut cache = BTreeMap::new();
        let mut bytes = 0;
        let mut doc = crate::Document {
            key: Key::new("shared", "docs", "1"),
            title: "İLK".into(),
            text: "ŞİRKET 🦀".into(),
            fields: BTreeMap::new(),
            links: vec![],
        };
        let terms = vec!["ilk".into(), "sirket".into()];
        assert!(scratch.matches(&doc, &terms, &mut cache, &mut bytes));
        assert_eq!(cache.len(), 1);
        doc.title = "SON".into();
        assert!(!scratch.matches(&doc, &terms, &mut cache, &mut bytes));
        doc.text = "ABC".repeat(100000);
        assert!(scratch.matches(&doc, &["abc".into()], &mut cache, &mut bytes));
        assert_eq!(cache.len(), 1);
        assert!(bytes <= 256 * 1024);
        doc.text = "tiny".into();
        assert!(!scratch.matches(&doc, &["abc".into()], &mut cache, &mut bytes));
        assert!(scratch.text.capacity() <= 128 * 1024);
        assert!(scratch.matches(&doc, &[], &mut cache, &mut bytes));
    }
}
#[cfg(test)]
mod grouped_tests;
mod mapped;
mod paged;
pub(crate) use paged::KeyCursor;
mod ranges;
mod record_spool;
mod reuse;
mod streaming;
#[cfg(test)]
mod window_tests;
static TEMP: AtomicU64 = AtomicU64::new(0);

const READ_WINDOW: usize = 64 * 1024;
const READ_GAP: u64 = 4096;

#[derive(Default, Debug)]
pub(crate) struct BatchReadStats {
    pub requests: usize,
    pub requested_bytes: u64,
    pub oversized_documents: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Term {
    Scope(String),
    Collection(String, String),
    Exact(String, String, String, String),
    Numeric(String, String, String, i64),
    Gram(String, String),
    Link(Key),
}

fn terms(stored: &StoredDocument) -> Vec<Term> {
    let d = &stored.document;
    let k = &d.key;
    let mut result = vec![
        Term::Scope(k.scope.clone()),
        Term::Collection(k.scope.clone(), k.collection.clone()),
    ];
    for (field, value) in &d.fields {
        if value.is_array() || value.is_object() {
            continue;
        }
        result.push(Term::Exact(
            k.scope.clone(),
            k.collection.clone(),
            field.clone(),
            value.to_string(),
        ));
        if let Some(n) = value.as_i64() {
            result.push(Term::Numeric(
                k.scope.clone(),
                k.collection.clone(),
                field.clone(),
                n,
            ));
        }
    }
    for key in d.links.iter().collect::<BTreeSet<_>>() {
        result.push(Term::Link(key.clone()));
    }
    result
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    key: Key,
    offset: u64,
    len: u32,
    checksum: u32,
    version: u64,
    deleted: bool,
}

/// One entry a run source writer wrote, for `Builder::from_written`.
pub(crate) enum Written {
    Put {
        key: Key,
        /// File offset of the entry payload.
        offset: u64,
        len: u32,
        /// CRC of the payload bytes.
        checksum: u32,
        version: u64,
    },
    Delete {
        key: Key,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "RawPosting", into = "RawPosting")]
struct Posting {
    offset: u64,
    count: u32,
    /// Encoded bytes at `offset`. Serialized forms (SEG04 JSON directory,
    /// seal v1) carry only offset and count and describe raw u32 lists.
    len: u32,
}
/// The persisted JSON form of a raw posting; unchanged since SEG04.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPosting {
    offset: u64,
    count: u32,
}
impl From<RawPosting> for Posting {
    fn from(p: RawPosting) -> Self {
        Self::raw(p.offset, p.count)
    }
}
impl From<Posting> for RawPosting {
    fn from(p: Posting) -> Self {
        Self {
            offset: p.offset,
            count: p.count,
        }
    }
}
impl Posting {
    /// A raw SEG04/SEG05 list of `count` little-endian u32 ids.
    const fn raw(offset: u64, count: u32) -> Self {
        Self {
            offset,
            count,
            len: count.wrapping_mul(4),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg(test)]
struct Directory {
    records: Vec<Record>,
    postings: Vec<(Term, Posting)>,
}

pub(crate) struct Builder {
    source_references: bool,
    /// Writes packed postings (source-referencing layout, SEG07, only).
    packed: bool,
    temporary: PathBuf,
    target: PathBuf,
    writer: Option<BufWriter<File>>,
    offset: u64,
    sequence: u64,
    records: record_spool::Records,
    postings: crate::spill::Spills,
    // Leases are last: release reservations after owned buffers and spill files.
    _write_lease: crate::write_budget::Lease<'static>,
    _posting_lease: crate::write_budget::Lease<'static>,
    _working_lease: Option<crate::write_budget::Lease<'static>>,
}

impl Builder {
    pub fn new(
        target: &Path,
        sequence: u64,
        checkpoint_end: u64,
        checkpoint_crc: u32,
    ) -> Result<Self> {
        Self::new_layout(target, sequence, checkpoint_end, checkpoint_crc, false)
    }

    fn new_layout(
        target: &Path,
        sequence: u64,
        checkpoint_end: u64,
        checkpoint_crc: u32,
        source_references: bool,
    ) -> Result<Self> {
        // Acquire posting quota before I/O quota: waiters must not hold all I/O
        // reservations while active builders need I/O to finish and release.
        let working_lease = crate::write_budget::builder_working()?;
        let posting_lease = crate::write_budget::reserve_postings()?;
        let write_lease = crate::write_budget::reserve(16 * 1024, 16 * 1024)?;
        let temporary = target.with_extension(format!(
            "build-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let file = deny_writers(OpenOptions::new().read(true).write(true).create_new(true))
            .open(&temporary)?;
        let mut writer = BufWriter::with_capacity(8 * 1024, file);
        let packed = source_references;
        let magic = if source_references {
            compact::FRONT_MAGIC
        } else {
            MAGIC
        };
        writer.write_all(magic)?;
        writer.write_all(&sequence.to_le_bytes())?;
        writer.write_all(&checkpoint_end.to_le_bytes())?;
        writer.write_all(&checkpoint_crc.to_le_bytes())?;
        Ok(Self {
            source_references,
            packed,
            _write_lease: write_lease,
            postings: crate::spill::Spills::new(temporary.clone(), posting_lease.bytes),
            _posting_lease: posting_lease,
            _working_lease: working_lease,
            records: record_spool::Records::new(&temporary)?,
            temporary,
            target: target.into(),
            writer: Some(writer),
            offset: HEADER_SIZE,
            sequence,
        })
    }

    fn record_count(&self) -> usize {
        self.records.count
    }
    fn last_record_key(&self) -> Option<&Key> {
        self.records.last.as_ref()
    }
    fn push_record(&mut self, record: Record) -> Result<()> {
        self.records.push(record)
    }
    pub fn add(&mut self, stored: &StoredDocument) -> Result<()> {
        self.add_document(stored, true)
    }

    #[cfg(test)]
    pub(crate) fn add_reused(&mut self, stored: &StoredDocument) -> Result<()> {
        self.add_document(stored, false)
    }

    fn add_document(&mut self, stored: &StoredDocument, index_terms: bool) -> Result<()> {
        if self.source_references {
            return Err(Error::Invalid(
                "source reference requires a validated entry".into(),
            ));
        }
        crate::validate_doc(&stored.document)?;
        if stored.version == 0 || stored.version > self.sequence {
            return Err(Error::Corrupt("invalid segment document version".into()));
        }
        if self
            .last_record_key()
            .is_some_and(|key| key >= &stored.document.key)
        {
            return Err(Error::Corrupt(
                "checkpoint keys must be strictly sorted".into(),
            ));
        }
        let id = u32::try_from(self.record_count())
            .map_err(|_| Error::Invalid("segment exceeds u32 record capacity".into()))?;
        let bytes = crate::payload::encode(stored)?;
        self.writer.as_mut().unwrap().write_all(&bytes)?;
        self.push_record(Record {
            key: stored.document.key.clone(),
            offset: self.offset,
            len: bytes.len() as u32,
            checksum: crc(&bytes),
            version: stored.version,
            deleted: false,
        })?;
        self.offset += bytes.len() as u64;
        if index_terms {
            self.index_document(stored, id)?;
        }
        Ok(())
    }

    fn index_document(&mut self, stored: &StoredDocument, id: u32) -> Result<()> {
        for term in terms(stored) {
            self.postings.add(term, id)?;
        }
        Ok(())
    }

    pub fn add_delete(&mut self, key: &Key) -> Result<()> {
        crate::validate_key(key)?;
        if self.last_record_key().is_some_and(|last| last >= key) {
            return Err(Error::Corrupt("unordered tombstone key".into()));
        }
        let offset = if self.source_references {
            0
        } else {
            self.offset
        };
        self.push_record(Record {
            key: key.clone(),
            offset,
            len: 0,
            checksum: 0,
            version: self.sequence,
            deleted: true,
        })?;
        Ok(())
    }

    pub fn finish(mut self) -> Result<DiskIndex> {
        let writer = self.writer.as_mut().unwrap();
        let postings = {
            let mut postings = posting_output(&self.temporary)?;
            self.postings.merge_with(
                writer,
                &mut self.offset,
                self.packed,
                |t, start, count, len| {
                    push_posting(
                        &mut postings,
                        t,
                        Posting {
                            offset: start,
                            count,
                            len,
                        },
                    )
                },
            )?;
            postings
        };
        self.finish_directory(postings)
    }

    pub(crate) fn finish_reused(mut self, inputs: &[(&DiskIndex, &[u32])]) -> Result<DiskIndex> {
        let postings = {
            let mut postings = posting_output(&self.temporary)?;
            reuse::merge_with(
                inputs,
                self.writer.as_mut().unwrap(),
                &mut self.offset,
                self.packed,
                |t, p| push_posting(&mut postings, t, p),
            )?;
            postings
        };
        self.finish_directory(postings)
    }

    pub(crate) fn finish_delta(
        mut self,
        index: &crate::index::Index,
        records: &BTreeMap<Key, u32>,
    ) -> Result<DiskIndex> {
        if records.len() != self.record_count() {
            return Err(Error::Corrupt("delta checkpoint record count".into()));
        }
        let remap = index.checkpoint_ids(records)?;
        let mut postings = posting_output(&self.temporary)?;
        let mut previous: Option<Term> = None;
        index.visit_terms(|term, posting| {
            let ids = remap.disk_ids(posting)?;
            let count = u32::try_from(ids.len())
                .map_err(|_| Error::Invalid("delta posting too large".into()))?;
            if count == 0 {
                return Ok(());
            }
            if ids
                .last()
                .is_some_and(|id| *id as usize >= self.record_count())
            {
                return Err(Error::Corrupt("delta checkpoint posting bounds".into()));
            }
            if previous.as_ref().is_some_and(|previous| previous >= &term) {
                return Err(Error::Corrupt("delta checkpoint dictionary order".into()));
            }
            let start = self.offset;
            let mut posting = Posting::raw(start, count);
            if self.packed {
                let writer = self.writer.as_mut().unwrap();
                let mut encoder = packed_postings::Encoder::default();
                for &id in &ids {
                    encoder.push(id, writer)?;
                }
                let (_, len) = encoder.finish(writer)?;
                self.offset += u64::from(len);
                posting.len = len;
                previous = Some(term.clone());
                push_posting(&mut postings, term, posting)?;
                return Ok(());
            }
            // Bounded I/O scratch; one term's remapped IDs, no global posting copy.
            for chunk in ids.chunks(2048) {
                let mut bytes = [0u8; 8192];
                for (slot, id) in chunk.iter().enumerate() {
                    bytes[slot * 4..slot * 4 + 4].copy_from_slice(&id.to_le_bytes());
                }
                let length = chunk.len() * 4;
                self.writer.as_mut().unwrap().write_all(&bytes[..length])?;
                self.offset += length as u64;
            }
            previous = Some(term.clone());
            push_posting(&mut postings, term, posting)?;
            Ok(())
        })?;
        self.finish_directory(postings)
    }

    fn finish_directory(mut self, postings: PostingOutput) -> Result<DiskIndex> {
        let mut postings = postings;
        let writer = self.writer.as_mut().unwrap();
        let directory_offset = self.offset;
        let mut sink = crate::bounded::Sink::new(&mut *writer, MAX_DIRECTORY as usize);
        // MET04 pages from the same record stream; on any failure the first
        // open derives them as before.
        let mut pages = paged::BuilderPages::new(&self.target).ok();
        let mut pages_failed = false;
        let mut live = 0usize;
        let mut feed = |record: &Record| -> Result<()> {
            if let Some(p) = pages.as_mut()
                && !pages_failed
                && p.push(record).is_err()
            {
                pages_failed = true;
            }
            live += usize::from(!record.deleted);
            Ok(())
        };
        // SEG07: the term pages are collected as they are written, so
        // the new index opens without parsing its directory again.
        let mut written = self.source_references.then(term_pages::Written::default);
        let encoded: Result<()> = (|| {
            if self.source_references {
                compact::write_directory_header(
                    &mut sink,
                    true,
                    self.records.count,
                    postings.count(),
                )?;
                self.records.write_binary_with(&mut sink, Some(&mut feed))?;
                let mut position = directory_offset + sink.written as u64;
                postings.write_binary(&mut sink, |starts, term, posting, bytes| {
                    if let Some(written) = written.as_mut() {
                        written.push(starts, term, position, bytes, posting.count)?;
                    }
                    position += bytes.len() as u64;
                    Ok(())
                })?;
                return Ok(());
            }
            sink.write_all(b"{\"records\":")?;
            self.records.write_json_with(&mut sink, Some(&mut feed))?;
            sink.write_all(b",\"postings\":")?;
            postings.write_json(&mut sink)?;
            sink.write_all(b"}")?;
            Ok(())
        })();
        if sink.exceeded {
            return Err(Error::Invalid("segment directory exceeds 256 MiB".into()));
        }
        if let Some(error) = sink.failure.take() {
            return Err(Error::Io(error));
        }
        encoded?;
        let directory_len = sink.written as u64;
        drop(postings);
        writer.flush()?;
        let end = directory_offset + directory_len;
        let checksum = { prefix_crc(writer.get_mut(), end)? };
        // prefix_crc changed the file position; flush already completed above.
        writer.get_mut().seek(SeekFrom::Start(end))?;
        let footer_magic = if self.source_references {
            compact::FRONT_FOOTER
        } else {
            FOOTER
        };
        let mut footer = footer_magic.to_vec();
        footer.extend_from_slice(&directory_offset.to_le_bytes());
        footer.extend_from_slice(&directory_len.to_le_bytes());
        footer.extend_from_slice(&checksum.to_le_bytes());
        footer.extend_from_slice(&crc(&footer).to_le_bytes());
        writer.write_all(&footer)?;
        writer.flush()?;
        // Same binding the first open checks: size, full footer CRC, sequence.
        let records = pages.take().filter(|_| !pages_failed).and_then(|p| {
            p.finish((end + FOOTER_SIZE, crc(&footer), self.sequence))
                .ok()
        });
        {
            crate::durable::sync(writer.get_ref())?;
        }
        let file = self
            .writer
            .take()
            .unwrap()
            .into_inner()
            .map_err(|e| Error::Io(e.into_error()))?;
        #[cfg(test)]
        compact::builder_stage("prepared");
        let index = match (records, written) {
            // Everything a directory parse would derive was kept while
            // writing; nothing is read back, and the writer's handle is
            // kept (a fresh open of a just-written file is slow on Windows).
            (Some(records), Some(written)) => DiskIndex::from_written(
                &self.target,
                file,
                records,
                written,
                live,
                self.sequence,
                self.packed,
            )?,
            // The footer CRC was just computed from the file; the open
            // checks the footer and parses the directory without reading
            // the file for its CRC a second time.
            _ => DiskIndex::open_written(&self.temporary)?,
        };
        if self.target.exists() {
            crate::durable::remove(&self.target)?;
        }
        #[cfg(test)]
        compact::builder_stage("unlinked");
        crate::durable::rename(&self.temporary, &self.target)?;
        #[cfg(test)]
        compact::builder_stage("published");
        Ok(index)
    }
}

impl Drop for Builder {
    fn drop(&mut self) {
        self.writer.take();
        let _ = std::fs::remove_file(&self.temporary);
    }
}

#[derive(Clone, Copy)]
struct PackedRecord {
    offset: u64,
    version: u64,
    group: u32,
    id_offset: u32,
    id_len: u32,
    len: u32,
    checksum: u32,
    deleted: bool,
}

/// Share mode of index and cache handles: others may read, rename and delete
/// the file, not write into it. Their blocks are checked once per handle, so
/// a later write in place could change an answer unnoticed.
#[cfg(windows)]
const DENY_WRITERS: u32 = 1 | 4;

/// `options` for creating an index or cache file whose handle goes on to
/// read it: no other writer while it is open.
pub(crate) fn deny_writers(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(windows)]
    {
        #[cfg_attr(test, allow(unused_imports))]
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(DENY_WRITERS);
    }
    options
}

/// Open an index or cache file for reading, and whether the handle itself
/// denies writers. It cannot while a handle with write access is open: the
/// one a commit wrote the file with and still reads it through. That handle
/// denies other writers, and a new index of the run keeps it
/// (`keep_write_guards`). Elsewhere than on Windows nothing is denied.
pub(crate) fn open_read_only(path: &Path) -> std::io::Result<(File, bool)> {
    #[cfg(windows)]
    {
        const SHARING_VIOLATION: i32 = 32;
        match deny_writers(OpenOptions::new().read(true)).open(path) {
            Err(e) if e.raw_os_error() == Some(SHARING_VIOLATION) => {}
            other => return other.map(|f| (f, true)),
        }
    }
    Ok((File::open(path)?, false))
}

pub(crate) struct DiskIndex {
    /// `file` denies writers itself.
    denies_writers: bool,
    /// Writer handles of this run's files, kept only to deny other writers
    /// where this index's own handles could not.
    write_guards: Vec<File>,
    /// Attached only before the index is shared, so every query on a handle
    /// sees one fixed choice for candidate generation and verification.
    words: Option<words::WordIndex>,
    order: Option<std::sync::Arc<order::OrderIndex>>,
    /// Derived caches found damaged while in use (`DAMAGED_WORDS`,
    /// `DAMAGED_ORDER`): no longer used by this handle, rebuilt by
    /// maintenance. A damaged cache is never the database's corruption.
    damaged: std::sync::atomic::AtomicU8,
    pub(crate) skipped: skipped::Skipped,
    /// A merge output opened from its builder: no open seal yet, so the next
    /// process open would verify it strictly. Maintenance opens it once
    /// more, sealed, even when every derived cache is already there.
    needs_seal: bool,
    /// SWSRT001 caches by field, loaded on first use: None when absent or
    /// unusable. The index is immutable, so a loaded cache stays valid.
    sorted: std::sync::Mutex<
        std::collections::BTreeMap<String, Option<std::sync::Arc<order::OrderIndex>>>,
    >,
    compact_directory: bool,
    /// SEG06: postings are packed (`packed_postings`), not raw u32.
    packed: bool,
    source_references: bool,
    payload_source: Option<RunFile>,
    /// The payload dictionary of the bound run source (FDBLOG07).
    dictionary: Option<std::sync::Arc<crate::payload::Dict>>,
    /// View of the payload source, used only while its lease denies writers.
    payload_view: Option<mapped::LazyView>,
    covering: covering::Covering,
    file: RunFile,
    verification: Option<block_check::Checks>,
    binary_payload: bool,
    paged: Option<paged::PagedRecords>,
    records: Vec<PackedRecord>,
    groups: Vec<(String, String)>,
    ids: String,
    postings: BTreeMap<Term, Posting>,
    term_pages: Option<term_pages::Pages>,
    pub sequence: u64,
    pub bytes: u64,
    pub posting_entries: u64,
    live_records: usize,
}

/// Sequential ids of one posting: raw u32 pieces or a SEG06 stream.
enum PostingIds {
    Raw {
        posting: Posting,
        slot: u32,
        previous: Option<u32>,
        bytes: Vec<u8>,
        at: usize,
    },
    Packed(packed_postings::Stream),
}
impl PostingIds {
    fn next(&mut self, index: &DiskIndex) -> Result<Option<u32>> {
        match self {
            Self::Raw {
                posting,
                slot,
                previous,
                bytes,
                at,
            } => {
                if *at == bytes.len() {
                    if *slot == posting.count {
                        return Ok(None);
                    }
                    let n = (posting.count - *slot).min(1024) as usize;
                    bytes.resize(n * 4, 0);
                    index.read_at(posting.offset + u64::from(*slot) * 4, bytes)?;
                    *slot += n as u32;
                    *at = 0;
                }
                let id = u32::from_le_bytes(bytes[*at..*at + 4].try_into().unwrap());
                *at += 4;
                if id as usize >= index.len() || previous.is_some_and(|old| old >= id) {
                    return Err(Error::Corrupt("invalid sorted posting list".into()));
                }
                *previous = Some(id);
                Ok(Some(id))
            }
            Self::Packed(stream) => {
                let limit = u32::try_from(index.len()).unwrap_or(u32::MAX);
                stream.next(|at, out| index.read_at(at, out), limit)
            }
        }
    }
}

impl DiskIndex {
    /// Source binding (checkpoint end, checkpoint CRC) recorded in this
    /// index's header, read through its own handle: opening a just-written
    /// file again by path is slow on Windows.
    pub(crate) fn header_binding(&self) -> Result<(u64, u32)> {
        let mut header = [0u8; HEADER_SIZE as usize];
        read_at(&self.file, 0, &mut header)?;
        Ok((
            u64::from_le_bytes(header[16..24].try_into().unwrap()),
            u32::from_le_bytes(header[24..28].try_into().unwrap()),
        ))
    }
}

// Positional I/O leaves the shared file cursor untouched. Hot readers of files
// that are not rewritten while open read through `mapped::LazyView` instead.
pub(crate) fn read_at(file: &impl Handle, mut offset: u64, mut buffer: &mut [u8]) -> Result<()> {
    let file = file.held()?;
    #[cfg(test)]
    file.check_read()?;
    while !buffer.is_empty() {
        #[cfg(windows)]
        let n = {
            use std::os::windows::fs::FileExt;
            file.seek_read(buffer, offset)?
        };
        #[cfg(unix)]
        let n = {
            use std::os::unix::fs::FileExt;
            file.read_at(buffer, offset)?
        };
        if n == 0 {
            return Err(Error::Corrupt("short segment read".into()));
        }
        offset += n as u64;
        buffer = &mut buffer[n..];
    }
    Ok(())
}

/// `DiskIndex::stored`.
pub(crate) struct Stored {
    pub key: Key,
    pub offset: u64,
    pub len: u32,
    pub checksum: u32,
    pub deleted: bool,
}

type KeyParts<'a> = (&'a str, &'a str, &'a str);

impl DiskIndex {
    fn term_cursor(&self) -> TermCursor<'_> {
        if let Some(pages) = &self.term_pages {
            return TermCursor::Pages(pages.cursor());
        }
        TermCursor::Memory(self.postings.iter())
    }
    pub(crate) fn memory_layout(&self, source_id: u64) -> crate::IndexMemoryLayout {
        let key_bytes =
            |key: &Key| key.scope.capacity() + key.collection.capacity() + key.id.capacity();
        let term_string_capacity_bytes = self
            .postings
            .keys()
            .map(|term| match term {
                Term::Scope(s) => s.capacity(),
                Term::Collection(s, c) | Term::Gram(s, c) => s.capacity() + c.capacity(),
                Term::Exact(s, c, f, v) => {
                    s.capacity() + c.capacity() + f.capacity() + v.capacity()
                }
                Term::Numeric(s, c, f, _) => s.capacity() + c.capacity() + f.capacity(),
                Term::Link(key) => key_bytes(key),
            })
            .sum();
        crate::IndexMemoryLayout {
            source_id,
            records: self.len(),
            record_vector_capacity_bytes: self.records.capacity()
                * std::mem::size_of::<PackedRecord>(),
            id_pool_capacity_bytes: self.ids.capacity(),
            group_string_capacity_bytes: self
                .groups
                .iter()
                .map(|(s, c)| s.capacity() + c.capacity())
                .sum(),
            paged_root_capacity_bytes: self.paged.as_ref().map_or(0, |p| p.capacities().0),
            paged_deletion_capacity_bytes: self.paged.as_ref().map_or(0, |p| p.capacities().1),
            terms: {
                {
                    self.term_pages
                        .as_ref()
                        .map_or(self.postings.len(), |p| p.count)
                }
            },
            term_page_root_capacity_bytes: self.term_pages.as_ref().map_or(0, |p| p.root_bytes()),
            term_string_capacity_bytes,
        }
    }
    pub fn open(path: &Path, binding: Option<(u64, u32)>) -> Result<Self> {
        Self::open_with_mode(path, binding, true)
    }
    pub(crate) fn open_existing(path: &Path, binding: Option<(u64, u32)>) -> Result<Self> {
        Self::open_checked(path, binding, true, true, true)
    }
    /// The index a builder just wrote, synced and checksummed from the file:
    /// footer and directory are checked; the full-file CRC is not read again.
    pub(crate) fn open_written(path: &Path) -> Result<Self> {
        Self::open_checked(path, None, false, true, false)
    }
    /// Everything an open derives, for comparing two opens of one index.
    #[cfg(test)]
    pub(crate) fn opened_state(&self) -> String {
        let (fences, collections, bloom) = self.term_pages.as_ref().unwrap().seal_parts();
        let paged = self.paged.as_ref().unwrap();
        let (deleted, last) = paged.seal_parts();
        format!(
            "{:?}",
            (
                (self.len(), self.sequence, self.bytes, paged.bytes),
                (
                    self.compact_directory,
                    self.packed,
                    self.source_references,
                    self.binary_payload,
                ),
                (self.posting_entries, self.live_records, &self.postings),
                (fences, collections, bloom.words()),
                (deleted, last),
            )
        )
    }
    /// A SEG05/06 index from the state its builder kept while writing it:
    /// record pages, term page fences with CRCs of the bytes written, and the
    /// live count. Term pages and record pages are still checked against
    /// those CRCs when a query reads them.
    fn from_written(
        path: &Path,
        file: File,
        paged: paged::PagedRecords,
        written: term_pages::Written,
        live: usize,
        sequence: u64,
        packed: bool,
    ) -> Result<Self> {
        let metadata = file.metadata()?;
        let bytes = metadata
            .len()
            .checked_add(paged.bytes)
            .ok_or_else(|| Error::Corrupt("index byte count overflow".into()))?;
        let file = RunFile::new(path, file)?;
        let (term_pages, entries) = written.finish(&file)?;
        Ok(Self {
            words: None,
            order: None,
            damaged: Default::default(),
            skipped: Default::default(),
            needs_seal: false,
            denies_writers: true,
            write_guards: Vec::new(),
            sorted: Default::default(),
            compact_directory: true,
            packed,
            source_references: true,
            payload_source: None,
            dictionary: None,
            payload_view: None,
            covering: covering::Covering::new(&metadata),
            file,
            verification: None,
            binary_payload: true,
            paged: Some(paged),
            records: Vec::new(),
            groups: Vec::new(),
            ids: String::new(),
            term_pages: Some(term_pages),
            postings: Default::default(),
            sequence,
            bytes,
            posting_entries: entries,
            live_records: live,
        })
    }
    fn open_with_mode(path: &Path, binding: Option<(u64, u32)>, streamed: bool) -> Result<Self> {
        Self::open_checked(path, binding, false, streamed, true)
    }
    fn open_checked(
        path: &Path,
        binding: Option<(u64, u32)>,
        cache_only: bool,
        streamed: bool,
        full_crc: bool,
    ) -> Result<Self> {
        let (mut file, denies_writers) = open_read_only(path)?;
        let metadata = file.metadata()?;
        let size = metadata.len();
        let covering = covering::Covering::new(&metadata);
        if size < HEADER_SIZE + FOOTER_SIZE {
            return Err(Error::Corrupt("truncated segment".into()));
        }
        let mut header = [0; HEADER_SIZE as usize];
        read_at(&file, 0, &mut header)?;
        let layout = compact::layout(&header[..8]);
        let (compact_directory, packed) = (
            layout.is_some(),
            layout.is_some_and(compact::Layout::packed),
        );
        if &header[..8] != MAGIC && &header[..8] != LEGACY_MAGIC && !compact_directory {
            return Err(Error::Corrupt("unsupported segment format".into()));
        }
        let binary_payload = &header[..8] == MAGIC || compact_directory;
        let sequence = u64::from_le_bytes(header[8..16].try_into().unwrap());
        let end = u64::from_le_bytes(header[16..24].try_into().unwrap());
        let log_crc = u32::from_le_bytes(header[24..28].try_into().unwrap());
        if binding.is_some_and(|expected| expected != (end, log_crc)) {
            return Err(Error::Corrupt("segment/checkpoint binding mismatch".into()));
        }
        let mut footer = [0; FOOTER_SIZE as usize];
        read_at(&file, size - FOOTER_SIZE, &mut footer)?;
        let footer_magic = if binary_payload {
            FOOTER
        } else {
            LEGACY_FOOTER
        };
        let footer_magic = if let Some(layout) = layout {
            layout.footer()
        } else {
            footer_magic
        };
        if &footer[..8] != footer_magic
            || crc(&footer[..28]) != u32::from_le_bytes(footer[28..32].try_into().unwrap())
        {
            return Err(Error::Corrupt("invalid segment footer".into()));
        }
        let offset = u64::from_le_bytes(footer[8..16].try_into().unwrap());
        let len = u64::from_le_bytes(footer[16..24].try_into().unwrap());
        if offset < HEADER_SIZE
            || len > MAX_DIRECTORY
            || offset.checked_add(len) != Some(size - FOOTER_SIZE)
        {
            return Err(Error::Corrupt("invalid segment directory bounds".into()));
        }
        let expected = u32::from_le_bytes(footer[24..28].try_into().unwrap());
        let source_references = compact_directory && compact::flags(&file, offset)?;
        if full_crc {
            checksum::check(&mut file, size - FOOTER_SIZE, expected)?;
        }
        let verification: Option<block_check::Checks> = None;
        if streamed {
            let prepare = if cache_only {
                paged::prepare_existing
            } else {
                paged::prepare
            };
            let (paged, parsed) =
                prepare(path, &mut file, size, crc(&footer), sequence, offset, len)?;
            let bytes = size
                .checked_add(paged.bytes)
                .ok_or_else(|| Error::Corrupt("index byte count overflow".into()))?;
            let file = RunFile::new(path, file)?;
            let term_pages = Some(term_pages::Pages::new(
                &file,
                parsed.pages,
                parsed.collections,
                parsed.bloom,
            )?);
            return Ok(Self {
                words: None,
                order: None,
                damaged: Default::default(),
                skipped: Default::default(),
                needs_seal: false,
                denies_writers,
                write_guards: Vec::new(),
                sorted: Default::default(),
                compact_directory,
                packed,
                source_references,
                payload_source: None,
                dictionary: None,
                payload_view: None,
                covering,
                file,
                verification,
                binary_payload,
                paged: Some(paged),
                records: Vec::new(),
                groups: Vec::new(),
                ids: String::new(),
                term_pages,
                postings: parsed.postings,
                sequence,
                bytes,
                posting_entries: parsed.entries,
                live_records: parsed.live,
            });
        }
        {
            let _ = cache_only;
            let parsed = streaming::read(&mut file, offset, len, sequence)?;
            let file = RunFile::new(path, file)?;
            let term_pages = Some(term_pages::Pages::new(
                &file,
                parsed.pages,
                parsed.collections,
                parsed.bloom,
            )?);
            Ok(Self {
                words: None,
                order: None,
                damaged: Default::default(),
                skipped: Default::default(),
                needs_seal: false,
                denies_writers,
                write_guards: Vec::new(),
                sorted: Default::default(),
                compact_directory,
                packed,
                source_references,
                payload_source: None,
                dictionary: None,
                payload_view: None,
                covering,
                file,
                verification,
                binary_payload,
                paged: None,
                records: parsed.records,
                groups: parsed.groups,
                ids: parsed.ids,
                term_pages,
                postings: parsed.postings,
                sequence,
                bytes: size,
                posting_entries: parsed.entries,
                live_records: parsed.live,
            })
        }
    }

    pub fn enable_paging(&mut self, path: &Path) -> Result<()> {
        if self.paged.is_some() {
            return Ok(());
        }
        let paged = paged::PagedRecords::prepare(path, self)?;
        self.bytes = self
            .bytes
            .checked_add(paged.bytes)
            .ok_or_else(|| Error::Corrupt("index byte count overflow".into()))?;
        self.paged = Some(paged);
        self.records = Vec::new();
        self.ids = String::new();
        self.groups = Vec::new();
        Ok(())
    }
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<()> {
        if let Some(checks) = &self.verification {
            checks.verify(&self.file, offset, buffer.len())?;
        }
        read_at(&self.file, offset, buffer)
    }
    fn payload_file(&self) -> Result<&RunFile> {
        if self.source_references {
            return self
                .payload_source
                .as_ref()
                .ok_or_else(|| Error::Corrupt("unbound SEG05 source".into()));
        }
        Ok(&self.file)
    }
    fn read_payload_at(&self, offset: u64, buffer: &mut [u8]) -> Result<()> {
        if self.source_references {
            let file = self.payload_file()?;
            return match &self.payload_view {
                Some(view) if self.covering.pinned() => view.read(file, offset, buffer),
                _ => read_at(file, offset, buffer),
            };
        }
        self.read_at(offset, buffer)
    }
    pub(crate) fn prepare_open_checks(&self, path: &Path) -> Result<()> {
        let size = self.file.metadata()?.len();
        let mut footer = [0; FOOTER_SIZE as usize];
        read_at(&self.file, size - FOOTER_SIZE, &mut footer)?;
        if crc(&footer[..28]) != u32::from_le_bytes(footer[28..].try_into().unwrap()) {
            return Err(Error::Corrupt("invalid segment footer".into()));
        }
        block_check::Checks::prepare(
            path,
            &self.file,
            size - FOOTER_SIZE,
            u32::from_le_bytes(footer[24..28].try_into().unwrap()),
        )
    }
    pub fn len(&self) -> usize {
        if let Some(paged) = &self.paged {
            return paged.len();
        }
        self.records.len()
    }
    fn key_parts(&self, id: u32) -> (&str, &str, &str) {
        let r = &self.records[id as usize];
        let (scope, collection) = &self.groups[r.group as usize];
        (
            scope,
            collection,
            &self.ids[r.id_offset as usize..(r.id_offset + r.id_len) as usize],
        )
    }
    /// Version of one record, from the index (no payload read).
    /// The key and version of a slot.
    pub(crate) fn identity(&self, id: u32) -> Result<(Key, u64)> {
        if let Some(paged) = &self.paged {
            let record = paged.record(id)?;
            return Ok((record.key, record.version));
        }
        Ok((self.key(id)?, self.record_version(id)?))
    }
    pub(crate) fn record_version(&self, id: u32) -> Result<u64> {
        Ok(self.metadata(id)?.version)
    }
    fn metadata(&self, id: u32) -> Result<PackedRecord> {
        if let Some(paged) = &self.paged {
            let r = paged.record(id)?;
            return Ok(PackedRecord {
                offset: r.offset,
                version: r.version,
                len: r.len,
                checksum: r.checksum,
                deleted: r.deleted,
                group: 0,
                id_offset: 0,
                id_len: 0,
            });
        }
        self.records
            .get(id as usize)
            .copied()
            .ok_or_else(|| Error::Corrupt("invalid metadata slot".into()))
    }

    /// Payloads are read from the run source, not from a copy in the index.
    pub(crate) fn references_source(&self) -> bool {
        self.source_references
    }
    /// The records are in a `records04.idx` file.
    pub(crate) fn has_record_file(&self) -> bool {
        self.paged.is_some()
    }
    /// Where a slot's payload is stored, with its key and CRC.
    pub(crate) fn stored(&self, id: u32) -> Result<Stored> {
        let r = self.record(id)?;
        Ok(Stored {
            key: r.key,
            offset: r.offset,
            len: r.len,
            checksum: r.checksum,
            deleted: r.deleted,
        })
    }
    pub(crate) fn payload_binding(&self, id: u32) -> Result<(u32, u32, u64, bool)> {
        let row = self.metadata(id)?;
        Ok((row.len, row.checksum, row.version, row.deleted))
    }
    fn record(&self, id: u32) -> Result<Record> {
        if let Some(paged) = &self.paged {
            return paged.record(id);
        }
        let r = self
            .records
            .get(id as usize)
            .ok_or_else(|| Error::Corrupt("invalid metadata slot".into()))?;
        Ok(Record {
            key: self.key(id)?,
            offset: r.offset,
            len: r.len,
            checksum: r.checksum,
            version: r.version,
            deleted: r.deleted,
        })
    }
    pub(crate) fn snapshot_key(&self, id: u32, cursor: &mut KeyCursor) -> Result<Key> {
        if let Some(paged) = &self.paged {
            paged.cursor_key(id, cursor)
        } else {
            self.key(id)
        }
    }
    pub fn key(&self, id: u32) -> Result<Key> {
        if let Some(paged) = &self.paged {
            return Ok(paged.record(id)?.key);
        }
        if id as usize >= self.records.len() {
            return Err(Error::Corrupt("invalid key slot".into()));
        }
        let (scope, collection, id) = self.key_parts(id);
        Ok(Key::new(scope, collection, id))
    }
    /// The first slot whose key is not before `key`.
    pub(crate) fn first_from(&self, key: &Key) -> Result<u32> {
        let around = match &self.paged {
            Some(paged) => paged.around(key),
            None => 0..self.len() as u32,
        };
        let (mut lo, mut hi) = (around.start, around.end);
        let mut cursor = KeyCursor::default();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.snapshot_key(mid, &mut cursor)? < *key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        Ok(lo)
    }
    pub fn version(&self, key: &Key) -> Result<Option<u64>> {
        match self.find(key)? {
            Some(id) if !self.deleted(id) => Ok(Some(self.metadata(id)?.version)),
            _ => Ok(None),
        }
    }
    pub fn contains_key(&self, key: &Key) -> Result<bool> {
        Ok(self.find(key)?.is_some())
    }
    pub fn deleted(&self, id: u32) -> bool {
        if let Some(paged) = &self.paged {
            return paged.deleted(id);
        }
        self.records[id as usize].deleted
    }
    pub fn find(&self, key: &Key) -> Result<Option<u32>> {
        if let Some(paged) = &self.paged {
            return paged.find(key);
        }
        Ok(self.find_parts((key.scope.as_str(), key.collection.as_str(), key.id.as_str())))
    }
    fn find_parts(&self, key: (&str, &str, &str)) -> Option<u32> {
        if self.records.is_empty()
            || key < self.key_parts(0)
            || key > self.key_parts(self.len() as u32 - 1)
        {
            return None;
        }
        let (mut lo, mut hi) = (0, self.len() as u32);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self.key_parts(mid).cmp(&key) {
                std::cmp::Ordering::Equal => return Some(mid),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }
    pub(crate) fn bounds(&self) -> Option<(KeyParts<'_>, KeyParts<'_>)> {
        if let Some(paged) = &self.paged {
            return paged.bounds().map(|(a, b)| {
                (
                    (a.scope.as_str(), a.collection.as_str(), a.id.as_str()),
                    (b.scope.as_str(), b.collection.as_str(), b.id.as_str()),
                )
            });
        }
        if self.len() == 0 {
            None
        } else {
            Some((self.key_parts(0), self.key_parts(self.len() as u32 - 1)))
        }
    }
    pub fn overlaps(&self, other: &Self) -> bool {
        match (self.bounds(), other.bounds()) {
            (Some((a, b)), Some((c, d))) => a <= d && c <= b,
            _ => false,
        }
    }
    pub fn hide_keys(&self, newer: &Self, mask: &mut [u64]) -> Result<()> {
        if !self.overlaps(newer) {
            return Ok(());
        }
        for n in 0..newer.len() as u32 {
            if let Some(id) = self.find(&newer.key(n)?)? {
                mask[id as usize / 64] |= 1 << (id % 64);
            }
        }
        Ok(())
    }
    pub fn get(&self, key: &Key) -> Result<Option<StoredDocument>> {
        self.find(key)?
            .filter(|id| !self.deleted(*id))
            .map(|id| self.read_document(id))
            .transpose()
    }
    /// A live document's fields; a large one's text is not kept.
    pub(crate) fn get_fields(
        &self,
        key: &Key,
    ) -> Result<Option<BTreeMap<String, serde_json::Value>>> {
        self.find(key)?
            .filter(|id| !self.deleted(*id))
            .map(|id| self.read_fields(id))
            .transpose()
    }

    /// A live slot's payload as stored (OFF1 or OFZ1), checked against its
    /// record's length and CRC; for copying into a merge.
    pub(crate) fn read_stored_payload(&self, id: u32) -> Result<Vec<u8>> {
        if id as usize >= self.len() || self.deleted(id) {
            return Err(Error::Corrupt("cannot copy invalid/tombstone slot".into()));
        }
        let r = self.metadata(id)?;
        let mut bytes = vec![0; r.len as usize];
        self.read_payload_at(r.offset, &mut bytes)?;
        if crc(&bytes) != r.checksum {
            return Err(self.damaged_document(id));
        }
        Ok(bytes)
    }

    /// Pass a live slot's payload as stored to `out` in `payload::PIECE`
    /// pieces; its CRC is checked after the last piece, and an error then
    /// fails the copy (merge outputs are unpublished until complete).
    pub(crate) fn copy_stored_payload(
        &self,
        id: u32,
        out: &mut dyn FnMut(&[u8]) -> Result<()>,
    ) -> Result<()> {
        if id as usize >= self.len() || self.deleted(id) {
            return Err(Error::Corrupt("cannot copy invalid/tombstone slot".into()));
        }
        let r = self.metadata(id)?;
        let len = r.len as usize;
        let mut piece = vec![0; crate::payload::PIECE.min(len)];
        let (mut state, mut at) = (!0, 0usize);
        while at < len {
            crate::engine::maintenance::check()?;
            let n = (len - at).min(piece.len());
            self.read_payload_at(r.offset + at as u64, &mut piece[..n])?;
            state = crate::format::crc_extend(state, &piece[..n]);
            out(&piece[..n])?;
            at += n;
        }
        if !state != r.checksum {
            return Err(self.damaged_document(id));
        }
        Ok(())
    }

    /// A live slot's stored payload length, CRC and version.
    pub(crate) fn stored_record(&self, id: u32) -> Result<(u32, u32, u64)> {
        if id as usize >= self.len() || self.deleted(id) {
            return Err(Error::Corrupt("invalid/tombstone slot record".into()));
        }
        let r = self.metadata(id)?;
        Ok((r.len, r.checksum, r.version))
    }

    /// Hydrate a slot already selected by the query's visibility mask.
    /// Payload CRC and key/version identity checks also apply to this path.
    pub(crate) fn read_selected_document(&self, id: u32) -> Result<StoredDocument> {
        if id as usize >= self.len() || self.deleted(id) {
            return Err(Error::Corrupt(
                "cannot hydrate invalid/tombstone slot".into(),
            ));
        }
        self.read_document(id)
    }

    fn read_text_document(
        &self,
        id: u32,
        cursor: &mut paged::TextCursor,
    ) -> Result<StoredDocument> {
        if let Some(paged) = &self.paged {
            paged.text_document(id, cursor, self.payload_file()?, self.dict())
        } else {
            self.read_document(id)
        }
    }
    pub(crate) fn read_document(&self, id: u32) -> Result<StoredDocument> {
        if let Some(paged) = &self.paged {
            let record = paged.record(id)?;
            let mut bytes = vec![0; record.len as usize];
            self.read_payload_at(record.offset, &mut bytes)?;
            if crc(&bytes) != record.checksum {
                return Err(self.damaged_document(id));
            }
            let stored = self.decode_payload(&bytes)?;
            if stored.document.key != record.key || stored.version != record.version {
                return Err(Error::Corrupt("segment document identity mismatch".into()));
            }
            return Ok(stored);
        }
        let r = self.metadata(id)?;
        let mut bytes = vec![0; r.len as usize];
        self.read_payload_at(r.offset, &mut bytes)?;
        self.decode_document(id, &bytes)
    }

    /// `take` of a slot's title and text, with the checks of `read_document`
    /// but without copying them. It must not read other documents.
    pub(crate) fn with_text<T>(&self, id: u32, take: impl FnOnce(&str, &str) -> T) -> Result<T> {
        let (true, Some(paged)) = (self.binary_payload, &self.paged) else {
            let document = self.read_document(id)?.document;
            return Ok(take(&document.title, &document.text));
        };
        let record = paged.record(id)?;
        let mut bytes = vec![0; record.len as usize];
        self.read_payload_at(record.offset, &mut bytes)?;
        if crc(&bytes) != record.checksum {
            return Err(self.damaged_document(id));
        }
        crate::payload::with_inflated(&bytes, self.dict(), |bytes| {
            let view = crate::payload::checked(bytes)?;
            let key = &record.key;
            if view.key_parts() != (key.scope.as_str(), key.collection.as_str(), key.id.as_str())
                || view.version() != record.version
            {
                return Err(Error::Corrupt("segment document identity mismatch".into()));
            }
            Ok(take(view.title(), view.text()))
        })
    }

    /// A slot's fields with the checks of `read_document` (CRC, key, version),
    /// without copying its title and text: order caches read one field of
    /// every document, and a 32 MiB text would otherwise be held twice.
    pub(crate) fn read_fields(&self, id: u32) -> Result<BTreeMap<String, serde_json::Value>> {
        if !self.binary_payload {
            return Ok(self.read_document(id)?.document.fields);
        }
        self.with_fields(id, &mut FieldReader::default(), |view| view.fields())
    }

    /// Whether each of `ranges` holds the integer a slot has in its field, as
    /// the posting lists of `terms` do; with the checks of `read_fields`.
    pub(crate) fn fields_within<'a>(
        &self,
        id: u32,
        ranges: impl IntoIterator<Item = &'a crate::Range>,
        reader: &mut FieldReader,
    ) -> Result<bool> {
        if !self.binary_payload {
            let fields = self.read_document(id)?.document.fields;
            return Ok(ranges.into_iter().all(|r| {
                (fields.get(&r.field).and_then(serde_json::Value::as_i64))
                    .is_some_and(|n| r.min <= n && n <= r.max)
            }));
        }
        self.with_fields(id, reader, |view| {
            for r in ranges {
                let n = view.integer_field(&r.field)?;
                if n.is_none_or(|n| n < r.min || r.max < n) {
                    return Ok(false);
                }
            }
            Ok(true)
        })
    }

    /// `take` of a slot's checked binary payload, without the text of a large
    /// one. It must not read other documents.
    fn with_fields<T>(
        &self,
        id: u32,
        reader: &mut FieldReader,
        take: impl FnOnce(&crate::payload::View<'_>) -> Result<T>,
    ) -> Result<T> {
        let FieldReader { cursor, payload } = reader;
        let r = match &self.paged {
            Some(paged) => paged.query_metadata(id, cursor)?,
            None => self.metadata(id)?,
        };
        let len = r.len as usize;
        let large;
        let bytes = if len > crate::payload::COMPRESS_MAX {
            // Large payloads are OFF1: read in pieces, keeping no text.
            let (mut state, mut at) = (!0, r.offset);
            (large, _) = crate::payload::read_without_text(len, &mut state, |piece| {
                self.read_payload_at(at, piece)?;
                at += piece.len() as u64;
                Ok(())
            })?;
            if !state != r.checksum {
                return Err(self.damaged_document(id));
            }
            &large
        } else {
            payload.resize(len, 0);
            self.read_payload_at(r.offset, payload)?;
            if crc(payload) != r.checksum {
                return Err(self.damaged_document(id));
            }
            &*payload
        };
        crate::payload::with_inflated(bytes, self.dict(), |bytes| {
            let view = crate::payload::checked(bytes)?;
            let parts = view.key_parts();
            let identity = match &self.paged {
                Some(paged) => paged.query_identity(id, cursor, parts)?,
                None => parts == self.key_parts(id),
            };
            if !identity || view.version() != r.version {
                return Err(Error::Corrupt("segment document identity mismatch".into()));
            }
            take(&view)
        })
    }

    fn decode_payload(&self, bytes: &[u8]) -> Result<StoredDocument> {
        if self.binary_payload {
            crate::payload::with_inflated(bytes, self.dict(), |bytes| {
                crate::payload::checked(bytes)?.to_document()
            })
        } else {
            crate::payload::decode_with(bytes, self.dict())
        }
    }
    fn dict(&self) -> Option<&crate::payload::Dict> {
        self.dictionary.as_deref()
    }

    fn binary_matches(
        &self,
        id: u32,
        scratch: &mut QueryTextScratch,
        terms: &[String],
        cache: &mut BTreeMap<String, String>,
        cached_bytes: &mut usize,
    ) -> Result<bool> {
        self.binary_matches_with_capture(id, scratch, terms, cache, cached_bytes, &mut |_, _, _| {})
    }

    fn binary_matches_with_capture(
        &self,
        id: u32,
        scratch: &mut QueryTextScratch,
        terms: &[String],
        cache: &mut BTreeMap<String, String>,
        cached_bytes: &mut usize,
        capture: &mut impl FnMut(u32, &crate::payload::View<'_>, &[u8]),
    ) -> Result<bool> {
        if scratch.read_window_enabled {
            return self.binary_window_matches(id, scratch, terms, cache, cached_bytes, capture);
        }
        self.binary_exact_matches(id, scratch, terms, cache, cached_bytes, capture)
    }

    fn query_metadata(&self, id: u32, scratch: &mut QueryTextScratch) -> Result<PackedRecord> {
        if let Some(paged) = &self.paged {
            return paged.query_metadata(id, &mut scratch.record_cursor);
        }
        self.metadata(id)
    }

    fn query_identity(
        &self,
        id: u32,
        scratch: &mut QueryTextScratch,
        parts: (&str, &str, &str),
    ) -> Result<bool> {
        if let Some(paged) = &self.paged {
            return paged.query_identity(id, &mut scratch.record_cursor, parts);
        }
        Ok(self.key_parts(id) == parts)
    }

    // Keep sparse/narrow verification on the original individual-read loop.
    #[inline(always)]
    fn binary_exact_matches(
        &self,
        id: u32,
        scratch: &mut QueryTextScratch,
        terms: &[String],
        cache: &mut BTreeMap<String, String>,
        cached_bytes: &mut usize,
        capture: &mut impl FnMut(u32, &crate::payload::View<'_>, &[u8]),
    ) -> Result<bool> {
        let r = self.query_metadata(id, scratch)?;
        scratch.payload.resize(r.len as usize, 0);
        {
            self.read_payload_at(r.offset, &mut scratch.payload)?;
        }
        {
            if !scratch.crc_matches(&scratch.payload, r.checksum) {
                return Err(self.damaged_document(id));
            }
        }
        let bytes = std::mem::take(&mut scratch.payload);
        let mut raw = std::mem::take(&mut scratch.inflated);
        let result = (|| {
            let body = raw.body(&bytes, self.dict())?;
            let view = { crate::payload::checked(body)? };
            if !self.query_identity(id, scratch, view.key_parts())? || view.version() != r.version {
                return Err(Error::Corrupt("segment document identity mismatch".into()));
            }
            let matched =
                scratch.matches_text(view.title(), view.text(), terms, cache, cached_bytes);
            if matched {
                capture(id, &view, body);
            }
            Ok(matched)
        })();
        scratch.payload = bytes;
        scratch.inflated = raw;
        result
    }

    #[inline(never)]
    fn binary_window_matches(
        &self,
        id: u32,
        scratch: &mut QueryTextScratch,
        terms: &[String],
        cache: &mut BTreeMap<String, String>,
        cached_bytes: &mut usize,
        capture: &mut impl FnMut(u32, &crate::payload::View<'_>, &[u8]),
    ) -> Result<bool> {
        let r = self.query_metadata(id, scratch)?;
        const WINDOW: usize = 256 * 1024;
        let read_limit = if let Some(limit) = scratch.read_limit {
            limit
        } else {
            let footer = if self.source_references {
                0
            } else {
                FOOTER_SIZE
            };
            let limit = self
                .payload_file()?
                .metadata()?
                .len()
                .checked_sub(footer)
                .ok_or_else(|| Error::Corrupt("segment payload read bounds".into()))?;
            scratch.read_limit = Some(limit);
            limit
        };
        let end = r
            .offset
            .checked_add(r.len as u64)
            .filter(|end| *end <= read_limit)
            .ok_or_else(|| Error::Corrupt("segment payload read bounds".into()))?;
        let adjacent = scratch.previous_end.is_some_and(|previous| {
            if previous == r.offset {
                return true;
            }
            if self.source_references {
                // FDBLOG04: 5-byte entry header, or footer8 + frame24 +
                // batch5 + entry5 at a checkpoint-frame boundary. Payloads
                // retain per-record CRC/schema/identity checks after slicing.
                return matches!(r.offset.checked_sub(previous), Some(5) | Some(42));
            }
            false
        });
        scratch.adjacent = if adjacent {
            scratch.adjacent.saturating_add(1)
        } else {
            0
        };
        scratch.previous_end = Some(end);
        let covered = scratch.read_len != 0
            && r.offset >= scratch.read_base
            && end <= scratch.read_base + scratch.read_len as u64;
        // Judge a completed window, not the freshly prefetched bytes. If less
        // than three quarters was useful, keep the rest of this query exact.
        // This bounds wasted read-ahead without penalizing every dense seed.
        if !covered && scratch.window_prefetched && scratch.window_used * 4 < scratch.read_len * 3 {
            scratch.read_window_enabled = false;
            scratch.read_len = 0;
            return self.binary_exact_matches(id, scratch, terms, cache, cached_bytes, capture);
        }
        {
            if !covered {
                // A broad seed alone is insufficient: require three physically
                // adjacent requested records before reading ahead. Sparse and
                // narrow queries keep exact individual reads.
                let length = if scratch.read_window_enabled
                    && scratch.adjacent >= 2
                    && r.len as usize <= WINDOW
                {
                    (read_limit - r.offset).min(WINDOW as u64) as usize
                } else {
                    r.len as usize
                };
                scratch.payload.resize(length, 0);
                scratch.read_len = 0;
                self.read_payload_at(r.offset, &mut scratch.payload)?;
                scratch.read_base = r.offset;
                scratch.read_len = length;
                scratch.window_used = 0;
                scratch.window_prefetched = length > r.len as usize;
            }
        }
        scratch.window_used = scratch
            .window_used
            .saturating_add(r.len as usize)
            .min(scratch.read_len);
        let start = (r.offset - scratch.read_base) as usize;
        let payload_range = start..start + r.len as usize;
        {
            if !scratch.crc_matches(&scratch.payload[payload_range.clone()], r.checksum) {
                return Err(self.damaged_document(id));
            }
        }
        // Take the reusable buffer so title/text can be borrowed while mutating fold scratch.
        let bytes = std::mem::take(&mut scratch.payload);
        let mut raw = std::mem::take(&mut scratch.inflated);
        let result = (|| {
            let body = raw.body(&bytes[payload_range], self.dict())?;
            let view = { crate::payload::checked(body)? };
            if !self.query_identity(id, scratch, view.key_parts())? || view.version() != r.version {
                return Err(Error::Corrupt("segment document identity mismatch".into()));
            }
            let matched =
                scratch.matches_text(view.title(), view.text(), terms, cache, cached_bytes);
            if matched {
                capture(id, &view, body);
            }
            Ok(matched)
        })();
        scratch.payload = bytes;
        scratch.inflated = raw;
        result
    }

    fn broad_payload_seed(&self, group: &[Posting]) -> bool {
        self.live_records >= 64
            && group.iter().map(|p| p.count as u64).sum::<u64>()
                >= self.live_records.div_ceil(2) as u64
    }

    fn decode_document(&self, id: u32, bytes: &[u8]) -> Result<StoredDocument> {
        let r = self.metadata(id)?;
        if bytes.len() != r.len as usize || crc(bytes) != r.checksum {
            return Err(self.damaged_document(id));
        }
        let stored = self.decode_payload(bytes)?;
        let key = &stored.document.key;
        let identity = if let Some(paged) = &self.paged {
            key == &paged.record(id)?.key
        } else {
            (key.scope.as_str(), key.collection.as_str(), key.id.as_str()) == self.key_parts(id)
        };
        if !identity || stored.version != r.version {
            return Err(Error::Corrupt("segment document identity mismatch".into()));
        }
        Ok(stored)
    }

    /// Sorted visible slots, tagged with their final position in the global page.
    /// Nearby payloads share one read window; only selected payloads are decoded.
    pub(crate) fn read_selected_batch(
        &self,
        slots: &[(u32, usize)],
        scratch: &mut Vec<u8>,
        output: &mut Vec<(usize, StoredDocument)>,
    ) -> Result<BatchReadStats> {
        let mut previous = None;
        for &(id, _) in slots {
            if id as usize >= self.len() || self.deleted(id) || previous.is_some_and(|p| p >= id) {
                return Err(Error::Corrupt("unordered or deleted selected slot".into()));
            }
            previous = Some(id);
        }
        let mut stats = BatchReadStats::default();
        // Reuse one checked metadata leaf while hydrating a sorted page. The
        // payload still gets its own CRC, schema and key/version checks.
        let mut metadata = QueryTextScratch::default();
        let mut start = 0;
        while start < slots.len() {
            let (id, position) = slots[start];
            let first = self.query_metadata(id, &mut metadata)?;
            if first.len as usize > READ_WINDOW {
                output.push((position, self.read_selected_document(id)?));
                stats.requests += 1;
                stats.requested_bytes += first.len as u64;
                stats.oversized_documents += 1;
                start += 1;
                continue;
            }
            let offset = first.offset;
            let mut end = offset
                .checked_add(first.len as u64)
                .ok_or_else(|| Error::Corrupt("selected payload end overflow".into()))?;
            let mut next = start + 1;
            while next < slots.len() {
                let r = self.query_metadata(slots[next].0, &mut metadata)?;
                let record_end = r
                    .offset
                    .checked_add(r.len as u64)
                    .ok_or_else(|| Error::Corrupt("selected payload end overflow".into()))?;
                if r.offset < end
                    || r.offset - end > READ_GAP
                    || record_end - offset > READ_WINDOW as u64
                {
                    break;
                }
                end = record_end;
                next += 1;
            }
            let len = usize::try_from(end - offset)
                .map_err(|_| Error::Corrupt("selected read length overflow".into()))?;
            if scratch.capacity() < len {
                scratch.reserve_exact(len.saturating_sub(scratch.len()));
            }
            scratch.resize(len, 0);
            {
                self.read_payload_at(offset, scratch)?;
            }
            stats.requests += 1;
            stats.requested_bytes += len as u64;
            for &(id, position) in &slots[start..next] {
                let r = self.query_metadata(id, &mut metadata)?;
                let begin = (r.offset - offset) as usize;
                let bytes = scratch
                    .get(begin..begin + r.len as usize)
                    .ok_or_else(|| Error::Corrupt("invalid grouped payload bounds".into()))?;
                output.push((
                    position,
                    self.decode_selected(id, &r, bytes, &mut metadata)?,
                ));
            }
            start = next;
        }
        Ok(stats)
    }

    fn decode_selected(
        &self,
        id: u32,
        record: &PackedRecord,
        bytes: &[u8],
        scratch: &mut QueryTextScratch,
    ) -> Result<StoredDocument> {
        if bytes.len() != record.len as usize || crc(bytes) != record.checksum {
            return Err(self.damaged_document(id));
        }
        let stored = self.decode_payload(bytes)?;
        let key = &stored.document.key;
        if stored.version != record.version
            || !self.query_identity(id, scratch, (&key.scope, &key.collection, &key.id))?
        {
            return Err(Error::Corrupt("segment document identity mismatch".into()));
        }
        Ok(stored)
    }

    fn one(&self, term: Term) -> Result<Vec<Posting>> {
        if let Some(pages) = &self.term_pages {
            return Ok(pages.get(&term)?.into_iter().collect());
        }
        Ok(self.postings.get(&term).copied().into_iter().collect())
    }
    fn posting_range(&self, min: Term, max: Term) -> Result<Vec<Posting>> {
        if let Some(pages) = &self.term_pages {
            return pages.range(&min, &max);
        }
        Ok(self.postings.range(min..=max).map(|(_, p)| *p).collect())
    }
    fn range_batches(
        &self,
        min: &Term,
        max: &Term,
        size: usize,
        mut each: impl FnMut(&[Posting]) -> Result<()>,
    ) -> Result<()> {
        if let Some(pages) = &self.term_pages {
            return pages.range_batches(min, max, size, each);
        }
        each(&self.posting_range(min.clone(), max.clone())?)
    }
    fn collections(&self, q: &Query) -> BTreeSet<&str> {
        // Returned references belong to this index; query collections are handled
        // by the caller via a separate owned set below.
        if let Some(pages) = &self.term_pages {
            return pages
                .collections
                .iter()
                .filter(|(s, c)| {
                    s == &q.scope && q.collection.as_ref().is_none_or(|wanted| wanted == c)
                })
                .map(|(_, c)| c.as_str())
                .collect();
        }
        self.postings
            .keys()
            .filter_map(|t| match t {
                Term::Collection(s, c)
                    if s == &q.scope && q.collection.as_ref().is_none_or(|wanted| wanted == c) =>
                {
                    Some(c.as_str())
                }
                _ => None,
            })
            .collect()
    }
    /// Sequential ids of `p`, raw or packed, validated as they are read.
    fn posting_stream(&self, p: Posting) -> Result<PostingIds> {
        if self.packed {
            return Ok(PostingIds::Packed(packed_postings::Stream::new(
                p.offset, p.len, p.count,
            )?));
        }
        if p.len != p.count.wrapping_mul(4) {
            return Err(Error::Corrupt("raw posting length".into()));
        }
        Ok(PostingIds::Raw {
            posting: p,
            slot: 0,
            previous: None,
            bytes: Vec::new(),
            at: 0,
        })
    }
    /// Every id of `p`, raw (SEG04/SEG05) or packed (SEG06, SEG07), validated.
    fn posting_ids(&self, p: Posting, out: &mut Vec<u32>) -> Result<()> {
        let mut bytes = vec![0; p.len as usize];
        self.read_at(p.offset, &mut bytes)?;
        if self.packed {
            let limit = u32::try_from(self.len()).unwrap_or(u32::MAX);
            return packed_postings::View::new(&bytes, p.count, limit)?.decode(out);
        }
        if p.len != p.count.wrapping_mul(4) {
            return Err(Error::Corrupt("raw posting length".into()));
        }
        out.clear();
        let mut previous = None;
        for chunk in bytes.as_chunks::<4>().0 {
            let id = u32::from_le_bytes(*chunk);
            if id as usize >= self.len() || previous.is_some_and(|old| old >= id) {
                return Err(Error::Corrupt("invalid sorted posting list".into()));
            }
            previous = Some(id);
            out.push(id);
        }
        Ok(())
    }
    fn id_at(&self, p: Posting, slot: u32) -> Result<u32> {
        let mut bytes = [0; 4];
        self.read_at(p.offset + slot as u64 * 4, &mut bytes)?;
        let id = u32::from_le_bytes(bytes);
        if id as usize >= self.len() {
            return Err(Error::Corrupt("posting record id out of range".into()));
        }
        Ok(id)
    }
    fn contains(&self, p: Posting, id: u32) -> Result<bool> {
        // A sorted, unique posting covering all record IDs needs no disk probe.
        if p.count as usize == self.live_records {
            return Ok(true);
        }
        if self.packed {
            let limit = u32::try_from(self.len()).unwrap_or(u32::MAX);
            return packed_postings::contains_at(
                |at, bytes| self.read_at(at, bytes),
                p.offset,
                p.len,
                p.count,
                limit,
                id,
            );
        }
        let (mut lo, mut hi) = (0, p.count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self.id_at(p, mid)?.cmp(&id) {
                std::cmp::Ordering::Equal => return Ok(true),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        Ok(false)
    }
    fn group_contains(&self, group: &[Posting], id: u32) -> Result<bool> {
        for &p in group {
            if self.contains(p, id)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// One bit per record that is in any posting of `group`.
    fn group_set(
        &self,
        group: &[Posting],
        cancel: Option<&crate::CancelToken>,
    ) -> Result<Vec<u64>> {
        let mut set = vec![0u64; self.len().div_ceil(64)];
        self.add_to_set(group, cancel, &mut set)?;
        Ok(set)
    }
    /// Sets the bit of every record in `group`. Postings that follow each
    /// other in the file, as those of a range do, share reads.
    fn add_to_set(
        &self,
        group: &[Posting],
        cancel: Option<&crate::CancelToken>,
        set: &mut [u64],
    ) -> Result<()> {
        const WINDOW: u64 = 64 * 1024;
        let (mut window, mut start) = (Vec::new(), 0u64);
        // End of the unbroken stretch of postings holding the current one.
        let (mut stretch, mut last) = (0u64, 0usize);
        for (n, &p) in group.iter().enumerate() {
            if n.is_multiple_of(64) {
                crate::cancel::check(cancel)?;
            }
            if !self.packed {
                let mut ids = self.posting_stream(p)?;
                while let Some(id) = ids.next(self)? {
                    set[id as usize / 64] |= 1 << (id % 64);
                }
                continue;
            }
            if n >= last {
                stretch = p.offset + u64::from(p.len);
                last = n + 1;
                while let Some(next) = group.get(last).filter(|next| next.offset == stretch) {
                    stretch += u64::from(next.len);
                    last += 1;
                }
            }
            let limit = u32::try_from(self.len()).unwrap_or(u32::MAX);
            let mut ids = packed_postings::Stream::new(p.offset, p.len, p.count)?;
            while let Some(id) = ids.next(
                |at, out| {
                    let end = at + out.len() as u64;
                    if at < start || end > start + window.len() as u64 {
                        window.resize((stretch - at).min(WINDOW.max(out.len() as u64)) as usize, 0);
                        start = at;
                        if let Err(e) = self.read_at(at, &mut window) {
                            window.clear();
                            return Err(e);
                        }
                    }
                    let from = (at - start) as usize;
                    out.copy_from_slice(&window[from..from + out.len()]);
                    Ok(())
                },
                limit,
            )? {
                set[id as usize / 64] |= 1 << (id % 64);
            }
        }
        Ok(())
    }
    fn read_small_group(&self, group: &[Posting]) -> Result<Vec<u32>> {
        let mut ids = vec![];
        let mut one = Vec::new();
        for &p in group {
            self.posting_ids(p, &mut one)?;
            ids.extend_from_slice(&one);
        }
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }

    // Preserve the original local Vec/block loop for offset pages. Keeping
    // this path separate avoids collector overhead on the legacy fallback.
    fn query_terms(q: &Query) -> Vec<String> {
        q.text
            .split_whitespace()
            .map(|term| {
                let mut normalized = String::new();
                crate::index::fold_into(term, &mut normalized);
                normalized
            })
            .collect()
    }
    pub(crate) fn authorize_text_covering(&self) {
        self.covering.authorize();
    }
    pub(crate) fn bind_text_source(&mut self, path: PathBuf, lease: SourceLease) -> Result<()> {
        if self.source_references {
            self.dictionary =
                crate::format::source_dictionary(&lease)?.map(crate::payload::Dict::shared);
            self.payload_source = Some(lease.run_file(&path)?);
            self.payload_view = Some(mapped::LazyView::of_source());
        }
        self.covering.bind_source(path, lease)
    }
    /// The bound run source's payload dictionary.
    pub(crate) fn dictionary(&self) -> Option<&std::sync::Arc<crate::payload::Dict>> {
        self.dictionary.as_ref()
    }
    /// Every text term is checked against the document unless the word
    /// dictionary answers it.
    fn verification_terms<'a>(
        &self,
        _q: &Query,
        terms: &'a [String],
    ) -> Result<std::borrow::Cow<'a, [String]>> {
        Ok(std::borrow::Cow::Borrowed(terms))
    }
    /// Exact search over the dictionary's slot list. Remaining posting groups
    /// filter it and only terms the dictionary does not answer are verified.
    #[allow(clippy::too_many_arguments)]
    fn word_matches(
        &self,
        mut word: WordFilter,
        groups: &[Vec<Posting>],
        mut wide: ranges::Wide,
        verification_terms: &[String],
        hidden: impl Fn(u32) -> bool,
        all_visible: bool,
        mode: crate::Match,
    ) -> Result<Vec<u32>> {
        if groups.iter().any(Vec::is_empty) {
            return Ok(Vec::new());
        }
        let verify: Vec<String> = verification_terms
            .iter()
            .filter(|t| !word.covered_terms.contains(t))
            .cloned()
            .collect();
        // A posting of every live slot holds whatever is asked, once per slot:
        // usually the collection's.
        let groups: Vec<_> = (groups.iter())
            .filter(|g| !g.iter().any(|p| p.count as usize == self.live_records))
            .cloned()
            .collect();
        if groups.is_empty() && wide.is_empty() && verify.is_empty() {
            if !all_visible {
                word.slots.retain(|&id| !(hidden(id) || self.deleted(id)));
            }
            return Ok(word.slots);
        }
        let mut budget = 256 * 1024usize;
        let mut posting_pages = posting_pages::Pages::new(&groups, &mut budget, self.live_records);
        let mut cached = Vec::with_capacity(groups.len());
        for group in &groups {
            let count = group.iter().map(|p| p.count as usize).sum::<usize>();
            if count <= 4096 && count * 4 <= budget && count < self.len() {
                cached.push(Some(self.read_small_group(group)?));
                budget -= count * 4;
            } else {
                cached.push(None);
            }
        }
        let mut folded = BTreeMap::<String, String>::new();
        let mut folded_bytes = 0usize;
        let mut scratch = QueryTextScratch {
            matching: Some(mode),
            ..QueryTextScratch::default()
        };
        let mut matched = Vec::new();
        wide.expect(self, word.slots.len(), None)?;
        let ranged = !wide.is_empty();
        'slots: for id in word.slots {
            if hidden(id) || self.deleted(id) {
                continue;
            }
            for (group, cache) in groups.iter().zip(&cached) {
                let found = match cache {
                    Some(ids) => ids.binary_search(&id).is_ok(),
                    None => posting_pages.contains_group(self, group, id)?,
                };
                if !found {
                    continue 'slots;
                }
            }
            if ranged && !wide.contains(self, id, None)? {
                continue;
            }
            if !verify.is_empty() {
                let include = if self.binary_payload {
                    self.binary_matches(id, &mut scratch, &verify, &mut folded, &mut folded_bytes)?
                } else {
                    let d = self.read_document(id)?.document;
                    scratch.matches(&d, &verify, &mut folded, &mut folded_bytes)
                };
                if !include {
                    continue;
                }
            }
            matched.push(id);
        }
        Ok(matched)
    }

    pub fn matches(&self, q: &Query, hidden: impl Fn(u32) -> bool) -> Result<Vec<u32>> {
        let terms = Self::query_terms(q);
        let verification_terms = self.verification_terms(q, &terms)?;
        let mut groups = vec![match &q.collection {
            Some(c) => self.one(Term::Collection(q.scope.clone(), c.clone()))?,
            None => self.one(Term::Scope(q.scope.clone()))?,
        }];
        if self.term_pages.is_some() && groups[0].is_empty() {
            return Ok(Vec::new());
        }
        let collections = self.collections(q);
        for (field, value) in &q.exact {
            let mut group = vec![];
            for c in &collections {
                group.extend(self.one(Term::Exact(
                    q.scope.clone(),
                    c.to_string(),
                    field.clone(),
                    value.to_string(),
                ))?);
            }
            groups.push(group);
        }
        if let Some(key) = &q.linked_to {
            groups.push(self.one(Term::Link(key.clone()))?);
        }
        // Terms the dictionary does not answer are verified on each candidate.
        let word = self.word_filter(&terms, words::Need::All, None, q.matching)?;
        let mut wide = ranges::Wide::new(word.is_some());
        ranges::groups(self, q, word.is_some().then_some(&mut wide), &mut groups)?;
        if let Some(word) = word {
            return self.word_matches(
                word,
                &groups,
                wide,
                &verification_terms,
                hidden,
                false,
                q.matching,
            );
        }
        groups.sort_by_key(|g| g.iter().map(|p| p.count as u64).sum::<u64>());
        if groups[0].is_empty() {
            return Ok(vec![]);
        }
        // Query-local cache avoids repeated positional probes for small lists.
        // It is capped at 256 KiB and is released when this search returns.
        let mut cache_budget = 256 * 1024usize;
        let mut posting_pages =
            posting_pages::Pages::new(&groups[1..], &mut cache_budget, self.live_records);
        let mut cached = Vec::with_capacity(groups.len() - 1);
        for group in &groups[1..] {
            let count = group.iter().map(|p| p.count as usize).sum::<usize>();
            if count <= 4096 && count * 4 <= cache_budget && count < self.len() {
                cached.push(Some(self.read_small_group(group)?));
                cache_budget -= count * 4;
            } else {
                cached.push(None);
            }
        }
        // Query-local reuse of identical content; bounded to 256 KiB. Titles
        // remain independently verified so cross-record text cannot leak.
        let mut folded_content = BTreeMap::<String, String>::new();
        let mut folded_bytes = 0usize;
        let mut text_scratch = QueryTextScratch {
            matching: Some(q.matching),
            read_window_enabled: self.broad_payload_seed(&groups[0]),
            ..Default::default()
        };
        let mut text_cursor = paged::TextCursor::default();
        // Stream the smallest posting group in blocks; no full list hydration.
        let mut matched = vec![];
        for &p in &groups[0] {
            let mut ids = self.posting_stream(p)?;
            while let Some(id) = ids.next(self)? {
                if hidden(id) {
                    continue;
                }
                if self.deleted(id) {
                    continue;
                }
                let mut include = true;
                for (group, cached) in groups[1..].iter().zip(&cached) {
                    let found = if let Some(ids) = cached {
                        ids.binary_search(&id).is_ok()
                    } else {
                        posting_pages.contains_group(self, group, id)?
                    };
                    if !found {
                        include = false;
                        break;
                    }
                }
                if include && !verification_terms.is_empty() {
                    if self.binary_payload {
                        include = self.binary_matches(
                            id,
                            &mut text_scratch,
                            &verification_terms,
                            &mut folded_content,
                            &mut folded_bytes,
                        )?;
                    } else {
                        let d = self.read_text_document(id, &mut text_cursor)?.document;
                        include = text_scratch.matches(
                            &d,
                            &verification_terms,
                            &mut folded_content,
                            &mut folded_bytes,
                        );
                    }
                }
                if include {
                    matched.push(id);
                }
            }
        }
        matched.sort_unstable();
        matched.dedup();
        Ok(matched)
    }

    pub fn visible_count(&self, mask: &[u64]) -> Result<usize> {
        let mut hidden_live = 0;
        for (word, &bits) in mask.iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let id = word * 64 + bits.trailing_zeros() as usize;
                if id < self.len() && !self.deleted(id as u32) {
                    hidden_live += 1;
                }
                bits &= bits - 1;
            }
        }
        self.live_records
            .checked_sub(hidden_live)
            .ok_or_else(|| Error::Corrupt("invalid live visibility count".into()))
    }

    /// Exact total and a bounded prefix of IDs in key order. A per-run prefix
    /// of offset + limit contains every candidate for that global page.
    pub fn prefix_matches(
        &self,
        q: &Query,
        mask: &[u64],
        limit: usize,
        token: Option<&crate::CancelToken>,
    ) -> Result<(usize, Vec<u32>)> {
        self.prefix_matches_with_capture(q, mask, limit, token, &mut |_, _, _| {})
    }

    pub(crate) fn prefix_matches_checked(
        &self,
        q: &Query,
        mask: &[u64],
        limit: usize,
        run: usize,
        page: &mut CheckedPage,
        token: Option<&crate::CancelToken>,
    ) -> Result<(usize, Vec<u32>)> {
        self.prefix_matches_with_capture(q, mask, limit, token, &mut |id, view, bytes| {
            page.retain(run, id, view, bytes);
        })
    }

    fn prefix_matches_with_capture(
        &self,
        q: &Query,
        mask: &[u64],
        limit: usize,
        token: Option<&crate::CancelToken>,
        capture: &mut impl FnMut(u32, &crate::payload::View<'_>, &[u8]),
    ) -> Result<(usize, Vec<u32>)> {
        crate::cancel::check(token)?;
        let visible = self.visible_count(mask)?;
        let hidden = hide_after_cancel(token, |id: u32| {
            mask[id as usize / 64] & (1u64 << (id % 64)) != 0
        });
        let mut ids = BinaryHeap::with_capacity(limit.min(self.len()));
        let mut group = None;
        let mut capture_ids = true;
        // Within a union, collection/scalar-value postings are disjoint by
        // construction. IDs in each posting are increasing; after an ID exceeds
        // our largest retained ID the rest of that posting cannot improve it.
        let total = self.visit_matches_with_capture::<true>(
            q,
            hidden,
            Some(visible),
            limit,
            |id, n| {
                if group != Some(n) {
                    group = Some(n);
                    capture_ids = true;
                }
                if !capture_ids {
                    return;
                }
                if ids.len() < limit {
                    ids.push(id);
                } else if id < *ids.peek().unwrap() {
                    *ids.peek_mut().unwrap() = id;
                } else {
                    capture_ids = false;
                }
            },
            capture,
        )?;
        crate::cancel::check(token)?;
        Ok((total, ids.into_sorted_vec()))
    }

    fn visit_matches_with_capture<const COUNT: bool>(
        &self,
        q: &Query,
        hidden: impl Fn(u32) -> bool,
        visible_total: Option<usize>,
        capture_limit: usize,
        mut emit: impl FnMut(u32, usize),
        capture: &mut impl FnMut(u32, &crate::payload::View<'_>, &[u8]),
    ) -> Result<usize> {
        let terms = Self::query_terms(q);
        let verification_terms = self.verification_terms(q, &terms)?;
        let mut groups = vec![match &q.collection {
            Some(c) => self.one(Term::Collection(q.scope.clone(), c.clone()))?,
            None => self.one(Term::Scope(q.scope.clone()))?,
        }];
        if self.term_pages.is_some() && groups[0].is_empty() {
            return Ok(0);
        }
        let collections = self.collections(q);
        for (field, value) in &q.exact {
            let mut group = vec![];
            for c in &collections {
                group.extend(self.one(Term::Exact(
                    q.scope.clone(),
                    c.to_string(),
                    field.clone(),
                    value.to_string(),
                ))?);
            }
            groups.push(group);
        }
        if let Some(key) = &q.linked_to {
            groups.push(self.one(Term::Link(key.clone()))?);
        }
        // Terms the dictionary does not answer are verified on each candidate.
        let word = self.word_filter(&terms, words::Need::All, None, q.matching)?;
        let mut wide = ranges::Wide::new(word.is_some());
        ranges::groups(self, q, word.is_some().then_some(&mut wide), &mut groups)?;
        // Ascending exact slots; payloads are not read, so nothing is captured.
        if let Some(word) = word {
            let ids = self.word_matches(
                word,
                &groups,
                wide,
                &verification_terms,
                &hidden,
                // Neither a deleted slot nor a hidden one.
                visible_total == Some(self.len()),
                q.matching,
            )?;
            for &id in ids.iter().take(capture_limit) {
                emit(id, 0);
            }
            return Ok(ids.len());
        }
        groups.sort_by_key(|g| g.iter().map(|p| p.count as u64).sum::<u64>());
        if groups[0].is_empty() {
            return Ok(0);
        }
        // As with contains(), a posting covering every live record is a proven
        // full filter for a valid derived index. Visibility is counted from the
        // mask, excluding tombstones, so no stale or deleted row enters total.
        // Complete trigrams may use this only after source authorization;
        // other text still requires candidate verification.
        let fast_total = visible_total.filter(|_| {
            verification_terms.is_empty()
                && groups
                    .iter()
                    .all(|g| g.iter().any(|p| p.count as usize == self.live_records))
        });
        if fast_total == Some(0) {
            return Ok(0);
        }
        // Query-local cache avoids repeated positional probes for small lists.
        // It is capped at 256 KiB and is released when this search returns.
        let mut cache_budget = 256 * 1024usize;
        let mut posting_pages =
            posting_pages::Pages::new(&groups[1..], &mut cache_budget, self.live_records);
        let mut cached = Vec::with_capacity(groups.len() - 1);
        for group in &groups[1..] {
            let count = group.iter().map(|p| p.count as usize).sum::<usize>();
            if count <= 4096 && count * 4 <= cache_budget && count < self.len() {
                cached.push(Some(self.read_small_group(group)?));
                cache_budget -= count * 4;
            } else {
                cached.push(None);
            }
        }
        // Query-local reuse of identical content; bounded to 256 KiB. Titles
        // remain independently verified so cross-record text cannot leak.
        let mut folded_content = BTreeMap::<String, String>::new();
        let mut folded_bytes = 0usize;
        let mut text_scratch = QueryTextScratch {
            matching: Some(q.matching),
            read_window_enabled: self.broad_payload_seed(&groups[0]),
            ..Default::default()
        };
        let mut text_cursor = paged::TextCursor::default();
        // Stream the smallest posting group in blocks; no full list hydration.
        let mut total = 0;
        for (n, &p) in groups[0].iter().enumerate() {
            let mut ids = self.posting_stream(p)?;
            while let Some(id) = ids.next(self)? {
                if hidden(id) {
                    continue;
                }
                if self.deleted(id) {
                    continue;
                }
                let mut include = true;
                for (group, cached) in groups[1..].iter().zip(&cached) {
                    let found = if let Some(ids) = cached {
                        ids.binary_search(&id).is_ok()
                    } else {
                        posting_pages.contains_group(self, group, id)?
                    };
                    if !found {
                        include = false;
                        break;
                    }
                }
                if include && !verification_terms.is_empty() {
                    if self.binary_payload {
                        include = self.binary_matches_with_capture(
                            id,
                            &mut text_scratch,
                            &verification_terms,
                            &mut folded_content,
                            &mut folded_bytes,
                            capture,
                        )?;
                    } else {
                        let d = self.read_text_document(id, &mut text_cursor)?.document;
                        include = text_scratch.matches(
                            &d,
                            &verification_terms,
                            &mut folded_content,
                            &mut folded_bytes,
                        );
                    }
                }
                if include {
                    if COUNT {
                        total += 1;
                    }
                    emit(id, n);
                    if let Some(count) = fast_total
                        && total >= capture_limit
                    {
                        return Ok(count);
                    }
                }
            }
        }
        Ok(fast_total.unwrap_or(total))
    }
}

enum TermCursor<'a> {
    Memory(std::collections::btree_map::Iter<'a, Term, Posting>),
    Pages(term_pages::Cursor<'a>),
}
impl TermCursor<'_> {
    fn next(&mut self) -> Result<Option<(Term, Posting)>> {
        match self {
            Self::Memory(values) => Ok(values.next().map(|(t, p)| (t.clone(), *p))),
            Self::Pages(values) => values.next(),
        }
    }
}

/// `hidden` that hides every candidate once `token` is cancelled (checked
/// every 256 calls), so a scan drains without verifying more documents. The
/// caller checks the token after the scan; its counts are then discarded.
pub(crate) fn hide_after_cancel<'a>(
    token: Option<&'a crate::CancelToken>,
    hidden: impl Fn(u32) -> bool + 'a,
) -> impl Fn(u32) -> bool + 'a {
    let calls = std::cell::Cell::new(0u32);
    let cancelled = std::cell::Cell::new(false);
    move |id| {
        if let Some(token) = token {
            let n = calls.get().wrapping_add(1);
            calls.set(n);
            if n.is_multiple_of(256) && token.is_cancelled() {
                cancelled.set(true);
            }
            if cancelled.get() {
                return true;
            }
        }
        hidden(id)
    }
}
