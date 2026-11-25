//! Experimental derived word dictionary (SWWRD002) for one immutable run.
//! Version 2 adds a fence table: the first gram of every 128-entry directory
//! chunk, so one positional read finds a gram. Other versions are ignored.
//!
//! The file is a disposable cache. It is bound to the manifest identity of
//! its run and never replaces source or index validation. A missing, stale or
//! unreadable header simply leaves the run on the existing trigram path.
//!
//! Query terms are split on Unicode whitespace and folding never creates or
//! removes whitespace, so a folded term occurs in a folded field exactly when
//! it occurs inside one whitespace-separated token of that field. The
//! dictionary stores each folded token once with its sorted slot list, plus a
//! trigram index over the tokens themselves.
use super::{DiskIndex, Error, File, Path, Result, read_at};
use crate::access::TrackedMutex as Mutex;
use crate::format::crc;
#[cfg(test)]
use std::collections::BTreeMap;
use std::collections::HashMap;
#[cfg(test)]
use std::io::Write;

pub(super) const MAGIC: &[u8; 8] = b"SWWRD002";
pub(super) const VERSION: u32 = 2;
pub(super) const BLOCK: u64 = 64 * 1024;
pub(super) const HEADER: u64 = 128;
pub(super) const GRAM_ENTRY: u64 = 32;
pub(super) const FENCE_ENTRY: u64 = 16;
pub(super) const CHUNK: u64 = 128;
pub(super) const MAX_GRAM_BYTES: usize = 12;
pub(crate) const SUFFIX: &str = "words.idx";
/// A term whose rarest trigram names more dictionary tokens stays on the
/// existing trigram/early-exit path.
pub(crate) const MAX_TERM_TOKENS: u32 = 4096;
/// The rarest trigram list is decoded for planning only up to this length.
const MAX_RAREST_GRAM_TOKENS: u32 = 65536;
/// A first page for a single dictionary term uses the dictionary only when at
/// most this many candidate tokens remain; broader terms keep early exit.
pub(crate) const FIRST_PAGE_SINGLE_TOKENS: u32 = 64;
/// Word and prefix plans read tokens that start with the term in one pass
/// and check the rest one by one; a first page uses the dictionary while
/// both stay below these limits.
pub(crate) const FIRST_PAGE_BOUNDARY_TOKENS: usize = 512;
pub(crate) const FIRST_PAGE_RANGE_BYTES: u64 = 64 * 1024;
/// A word or prefix plan with at most this many trigram candidates reads
/// them one by one instead of searching for the prefix range.
const SMALL_PLAN: usize = 32;
/// Token texts met in the first levels of the prefix-range search are kept;
/// every search passes through them.
const CACHED_PROBE_LEVELS: u32 = 10;
/// Token records read per pass over a prefix range.
const RANGE_WINDOW: u64 = 256 * 1024;
const RANGE_TOKENS: u32 = 4096;

/// Candidate tokens for one query term.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    /// Sorted token ids outside `range`, read and checked one by one.
    pub(crate) tokens: Vec<u32>,
    /// Tokens that start with the term (word and prefix plans only).
    pub(crate) range: std::ops::Range<u32>,
    /// Record bytes of `range`.
    pub(crate) range_bytes: u64,
    boundary: bool,
}
impl Plan {
    /// No token, so no document of this run, matches the term.
    pub(crate) fn is_empty(&self) -> bool {
        self.tokens.is_empty() && self.range.is_empty()
    }
    /// Rough read cost, for ordering terms.
    pub(crate) fn cost(&self) -> u64 {
        self.tokens.len() as u64 + self.range_bytes / 64
    }
    /// Whether a single-term first page should use the dictionary instead of
    /// the trigram path's early exit.
    pub(crate) fn fits_first_page(&self) -> bool {
        if self.boundary {
            self.tokens.len() <= FIRST_PAGE_BOUNDARY_TOKENS
                && self.range_bytes <= FIRST_PAGE_RANGE_BYTES
        } else {
            self.tokens.len() <= FIRST_PAGE_SINGLE_TOKENS as usize
        }
    }
}

/// Grams that start with a character other than a letter or digit, followed
/// by a letter or digit, keyed by their last two characters. A word that
/// starts inside a token ("(ve", "x-if") follows such a character, so these
/// name every token where a two-character term starts a word after the
/// token's own start.
struct InnerStarts {
    keys: Vec<u64>,
    entries: Vec<u32>,
}

fn pair_key(pair: &str) -> Option<u64> {
    let b = pair.as_bytes();
    (b.len() <= 8).then(|| {
        let mut k = [0u8; 8];
        k[..b.len()].copy_from_slice(b);
        u64::from_be_bytes(k)
    })
}

/// Manifest identity of the run the dictionary was derived from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Binding {
    pub run: u64,
    pub end: u64,
    pub checksum: u32,
    pub sequence: u64,
    pub slots: u64,
}

#[derive(Clone, Copy, Debug)]
struct Header {
    binding: Binding,
    tokens: u64,
    grams: u64,
    off_offsets: u64,
    off_gram_postings: u64,
    off_gram_directory: u64,
    data_end: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GramEntry {
    offset: u64,
    len: u32,
    pub(crate) count: u32,
}

type Decision = (Vec<String>, Option<usize>, crate::Match, Vec<bool>);
const DECISIONS: usize = 16;

pub(crate) struct WordIndex {
    file: File,
    header: Header,
    crcs: Vec<u32>,
    checked: Mutex<Vec<bool>>,
    /// Recent per-query choices, so verification reuses the candidate
    /// generator's planning. A miss recomputes the same deterministic result.
    decisions: std::sync::Mutex<Vec<Decision>>,
    /// First gram of each directory chunk, read and checked on first use.
    fences: std::sync::OnceLock<Vec<Box<[u8]>>>,
    /// Built on the first two-character word or prefix term.
    inner_starts: std::sync::OnceLock<InnerStarts>,
    /// Token texts by id, from the top levels of the prefix-range search.
    probes: Mutex<HashMap<u32, Box<[u8]>>>,
    pub(crate) bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WordBuildStats {
    pub documents: u64,
    pub tokens: u64,
    pub grams: u64,
    pub word_postings: u64,
    pub gram_postings: u64,
    pub bytes: u64,
    /// Phase wall times in microseconds: payload read and decode, fold and
    /// tokenize (with spills), token merge and records, gram merge and
    /// directory, final assembly.
    pub phase_us: [u64; 5],
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

pub(super) fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn varint(bytes: &[u8], at: &mut usize) -> Result<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let b = *bytes
            .get(*at)
            .ok_or_else(|| Error::Corrupt("word dictionary varint bounds".into()))?;
        *at += 1;
        value |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(Error::Corrupt("word dictionary varint length".into()))
}

/// Strictly increasing u32 list stored as first value plus positive gaps.
fn read_sorted(
    bytes: &[u8],
    at: &mut usize,
    count: u64,
    limit: u64,
    out: &mut Vec<u32>,
) -> Result<()> {
    let mut previous: Option<u64> = None;
    for _ in 0..count {
        let gap = varint(bytes, at)?;
        let value = match previous {
            None => gap,
            Some(p) if gap > 0 => p
                .checked_add(gap)
                .ok_or_else(|| Error::Corrupt("word dictionary posting overflow".into()))?,
            Some(_) => return Err(Error::Corrupt("word dictionary posting order".into())),
        };
        if value >= limit {
            return Err(Error::Corrupt("word dictionary posting bounds".into()));
        }
        out.push(value as u32);
        previous = Some(value);
    }
    Ok(())
}

#[cfg(test)]
fn put_sorted(out: &mut Vec<u8>, values: &[u32]) {
    let mut previous = None;
    for &v in values {
        put_varint(
            out,
            previous.map_or(u64::from(v), |p: u32| u64::from(v - p)),
        );
        previous = Some(v);
    }
}

pub(super) fn token_grams(token: &str) -> Vec<String> {
    crate::index::grams(token).into_iter().collect()
}

/// Shared rule for builder and reader: a term needs at least one trigram.
fn term_grams(term: &str) -> Option<Vec<String>> {
    let grams = token_grams(term);
    (!grams.is_empty() && term.chars().count() >= 3 && !term.chars().any(char::is_whitespace))
        .then_some(grams)
}

impl WordIndex {
    /// Header, binding and block table only. Data blocks are checked on use.
    pub(crate) fn load(path: &Path, binding: Binding) -> Result<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        if size < HEADER + 4 {
            return Err(Error::Corrupt("word dictionary length".into()));
        }
        let mut h = [0u8; HEADER as usize];
        read_at(&file, 0, &mut h)?;
        if &h[..8] != MAGIC
            || u32_at(&h, 8) != VERSION
            || u64::from(u32_at(&h, 12)) != BLOCK
            || crc(&h[..124]) != u32_at(&h, 124)
        {
            return Err(Error::Corrupt("word dictionary header/version".into()));
        }
        let header = Header {
            binding: Binding {
                run: u64_at(&h, 16),
                end: u64_at(&h, 24),
                checksum: u32_at(&h, 32),
                sequence: u64_at(&h, 40),
                slots: u64_at(&h, 48),
            },
            tokens: u64_at(&h, 56),
            grams: u64_at(&h, 64),
            off_offsets: u64_at(&h, 80),
            off_gram_postings: u64_at(&h, 88),
            off_gram_directory: u64_at(&h, 96),
            data_end: u64_at(&h, 104),
        };
        if header.binding != binding {
            return Err(Error::Corrupt("word dictionary run binding".into()));
        }
        let ordered = u64_at(&h, 72) == HEADER
            && HEADER <= header.off_offsets
            && header.off_offsets.checked_add((header.tokens + 1) * 4)
                == Some(header.off_gram_postings)
            && header.off_gram_postings <= header.off_gram_directory
            && header.off_gram_directory.checked_add(
                header.grams * GRAM_ENTRY + header.grams.div_ceil(CHUNK) * FENCE_ENTRY,
            ) == Some(header.data_end)
            && header.off_gram_postings - header.off_offsets <= u64::from(u32::MAX) + 4
            && header.tokens < u64::from(u32::MAX);
        let blocks = (header.data_end - HEADER).div_ceil(BLOCK);
        if !ordered || size != header.data_end + blocks * 4 {
            return Err(Error::Corrupt("word dictionary section bounds".into()));
        }
        let mut table = vec![0u8; (blocks * 4) as usize];
        read_at(&file, header.data_end, &mut table)?;
        if crc(&table) != u32_at(&h, 112) {
            return Err(Error::Corrupt(
                "word dictionary block table checksum".into(),
            ));
        }
        let crcs = table
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect();
        Ok(Self {
            file,
            header,
            crcs,
            checked: Mutex::new(vec![false; blocks as usize]),
            decisions: std::sync::Mutex::new(Vec::new()),
            fences: std::sync::OnceLock::new(),
            inner_starts: std::sync::OnceLock::new(),
            probes: Mutex::new(HashMap::new()),
            bytes: size,
        })
    }

    pub(crate) fn cached_decision(
        &self,
        terms: &[String],
        limit: Option<usize>,
        mode: crate::Match,
    ) -> Option<Vec<bool>> {
        let cache = self.decisions.lock().ok()?;
        cache
            .iter()
            .find(|(t, l, m, _)| t.as_slice() == terms && *l == limit && *m == mode)
            .map(|(_, _, _, covered)| covered.clone())
    }
    pub(crate) fn remember_decision(
        &self,
        terms: &[String],
        limit: Option<usize>,
        mode: crate::Match,
        covered: &[bool],
    ) {
        if let Ok(mut cache) = self.decisions.lock() {
            if cache
                .iter()
                .any(|(t, l, m, _)| t.as_slice() == terms && *l == limit && *m == mode)
            {
                return;
            }
            if cache.len() == DECISIONS {
                cache.remove(0);
            }
            cache.push((terms.to_vec(), limit, mode, covered.to_vec()));
        }
    }

    /// Positional read; every touched data block is CRC-checked once per handle.
    fn read(&self, offset: u64, buffer: &mut [u8]) -> Result<()> {
        let end = offset
            .checked_add(buffer.len() as u64)
            .filter(|end| offset >= HEADER && *end <= self.header.data_end)
            .ok_or_else(|| Error::Corrupt("word dictionary read bounds".into()))?;
        if buffer.is_empty() {
            return Ok(());
        }
        {
            let mut checked = self
                .checked
                .lock()
                .map_err(|_| Error::Corrupt("word dictionary mutex poisoned".into()))?;
            let first = (offset - HEADER) / BLOCK;
            let last = (end - 1 - HEADER) / BLOCK;
            let mut scratch = Vec::new();
            for n in first..=last {
                let n = n as usize;
                if checked[n] {
                    continue;
                }
                let start = HEADER + n as u64 * BLOCK;
                scratch.resize((self.header.data_end - start).min(BLOCK) as usize, 0);
                read_at(&self.file, start, &mut scratch)?;
                if crc(&scratch) != self.crcs[n] {
                    return Err(Error::Corrupt(
                        "word dictionary block checksum mismatch".into(),
                    ));
                }
                checked[n] = true;
            }
        }
        read_at(&self.file, offset, buffer)
    }

    fn fences(&self) -> Result<&[Box<[u8]>]> {
        if let Some(f) = self.fences.get() {
            return Ok(f);
        }
        let count = self.header.grams.div_ceil(CHUNK);
        let mut bytes = vec![0u8; (count * FENCE_ENTRY) as usize];
        self.read(
            self.header.off_gram_directory + self.header.grams * GRAM_ENTRY,
            &mut bytes,
        )?;
        let mut fences: Vec<Box<[u8]>> = Vec::with_capacity(count as usize);
        for entry in bytes.as_chunks::<{ FENCE_ENTRY as usize }>().0 {
            let len = entry[0] as usize;
            if len == 0 || len > MAX_GRAM_BYTES {
                return Err(Error::Corrupt("word dictionary fence entry".into()));
            }
            let key: Box<[u8]> = entry[1..1 + len].into();
            if fences.last().is_some_and(|last| *last >= key) {
                return Err(Error::Corrupt("word dictionary fence order".into()));
            }
            fences.push(key);
        }
        let _ = self.fences.set(fences);
        Ok(self.fences.get().unwrap())
    }

    /// One positional read: the fence picks the chunk, the chunk is searched
    /// in memory, and its first gram must equal the fence.
    fn gram(&self, gram: &str) -> Result<Option<GramEntry>> {
        let key = gram.as_bytes();
        if key.len() > MAX_GRAM_BYTES || self.header.grams == 0 {
            return Ok(None);
        }
        let fences = self.fences()?;
        let chunk = fences.partition_point(|f| f.as_ref() <= key);
        if chunk == 0 {
            return Ok(None);
        }
        let start = (chunk as u64 - 1) * CHUNK;
        let count = CHUNK.min(self.header.grams - start);
        let mut entries = vec![0u8; (count * GRAM_ENTRY) as usize];
        self.read(
            self.header.off_gram_directory + start * GRAM_ENTRY,
            &mut entries,
        )?;
        let mut previous: Option<&[u8]> = None;
        for (n, entry) in entries
            .as_chunks::<{ GRAM_ENTRY as usize }>()
            .0
            .iter()
            .enumerate()
        {
            let len = entry[0] as usize;
            if len == 0 || len > MAX_GRAM_BYTES {
                return Err(Error::Corrupt("word dictionary gram entry".into()));
            }
            let current = &entry[1..1 + len];
            if (n == 0 && current != fences[chunk - 1].as_ref())
                || previous.is_some_and(|p| p >= current)
            {
                return Err(Error::Corrupt("word dictionary gram order".into()));
            }
            previous = Some(current);
            match current.cmp(key) {
                std::cmp::Ordering::Less => continue,
                std::cmp::Ordering::Greater => return Ok(None),
                std::cmp::Ordering::Equal => {
                    let found = GramEntry {
                        offset: u64_at(entry, 16),
                        len: u32_at(entry, 24),
                        count: u32_at(entry, 28),
                    };
                    let span = self.header.off_gram_directory - self.header.off_gram_postings;
                    if found.count == 0
                        || u64::from(found.count) > self.header.tokens
                        || found
                            .offset
                            .checked_add(u64::from(found.len))
                            .is_none_or(|e| e > span)
                    {
                        return Err(Error::Corrupt("word dictionary gram bounds".into()));
                    }
                    return Ok(Some(found));
                }
            }
        }
        Ok(None)
    }

    /// Candidate tokens for `term` under `mode`.
    ///
    /// Substring, and terms that do not start with a letter or digit: the
    /// trigram plan. Word and prefix: a match starts a word, so it starts
    /// either a token (the sorted prefix range) or follows a character other
    /// than a letter or digit inside one (the remaining candidates).
    pub(crate) fn plan_for(&self, term: &str, mode: crate::Match) -> Result<Option<Plan>> {
        let mut chars = term.chars();
        let boundary = mode != crate::Match::Substring
            && chars.next().is_some_and(char::is_alphanumeric)
            && chars.next().is_some()
            && !term.chars().any(char::is_whitespace);
        if !boundary {
            return Ok(self.plan(term)?.map(|tokens| Plan {
                tokens,
                ..Plan::default()
            }));
        }
        let mut tokens = if term.chars().count() >= 3 {
            match self.plan(term)? {
                Some(tokens) if tokens.len() <= SMALL_PLAN => {
                    return Ok(Some(Plan {
                        tokens,
                        boundary: true,
                        ..Plan::default()
                    }));
                }
                Some(tokens) => tokens,
                None => return Ok(None),
            }
        } else {
            self.inner_start_tokens(term)?
        };
        let range = self.prefix_range(term)?;
        tokens.retain(|t| !range.contains(t));
        if tokens.len() as u32 > MAX_TERM_TOKENS {
            return Ok(None);
        }
        let range_bytes = if range.is_empty() {
            0
        } else {
            let (start, _) = self.token_bounds(range.start)?;
            let (_, end) = self.token_bounds(range.end - 1)?;
            end - start
        };
        Ok(Some(Plan {
            tokens,
            range,
            range_bytes,
            boundary: true,
        }))
    }

    /// Tokens where the two-character `term` follows a character other
    /// than a letter or digit.
    fn inner_start_tokens(&self, term: &str) -> Result<Vec<u32>> {
        let Some(pair) = pair_key(term) else {
            return Err(Error::Invalid("word dictionary term pair".into()));
        };
        let starts = self.inner_starts()?;
        let first = starts.keys.partition_point(|k| *k < pair);
        let last = first + starts.keys[first..].partition_point(|k| *k == pair);
        let mut tokens = Vec::new();
        let mut list = Vec::new();
        for &n in &starts.entries[first..last] {
            let mut bytes = [0u8; GRAM_ENTRY as usize];
            self.read(
                self.header.off_gram_directory + u64::from(n) * GRAM_ENTRY,
                &mut bytes,
            )?;
            self.gram_tokens(self.entry(&bytes)?.1, &mut list)?;
            tokens.extend_from_slice(&list);
        }
        tokens.sort_unstable();
        tokens.dedup();
        Ok(tokens)
    }

    /// One directory entry: its gram and checked posting bounds.
    fn entry<'b>(&self, entry: &'b [u8]) -> Result<(&'b [u8], GramEntry)> {
        let len = entry[0] as usize;
        if len == 0 || len > MAX_GRAM_BYTES {
            return Err(Error::Corrupt("word dictionary gram entry".into()));
        }
        let found = GramEntry {
            offset: u64_at(entry, 16),
            len: u32_at(entry, 24),
            count: u32_at(entry, 28),
        };
        let span = self.header.off_gram_directory - self.header.off_gram_postings;
        if found.count == 0
            || u64::from(found.count) > self.header.tokens
            || found
                .offset
                .checked_add(u64::from(found.len))
                .is_none_or(|e| e > span)
        {
            return Err(Error::Corrupt("word dictionary gram bounds".into()));
        }
        Ok((&entry[1..1 + len], found))
    }

    fn inner_starts(&self) -> Result<&InnerStarts> {
        if let Some(s) = self.inner_starts.get() {
            return Ok(s);
        }
        let mut pairs: Vec<(u64, u32)> = Vec::new();
        let mut previous: Vec<u8> = Vec::new();
        let mut bytes = Vec::new();
        let mut first = 0u64;
        while first < self.header.grams {
            let count = (CHUNK * 16).min(self.header.grams - first);
            bytes.resize((count * GRAM_ENTRY) as usize, 0);
            self.read(
                self.header.off_gram_directory + first * GRAM_ENTRY,
                &mut bytes,
            )?;
            for (n, raw) in bytes
                .as_chunks::<{ GRAM_ENTRY as usize }>()
                .0
                .iter()
                .enumerate()
            {
                let (gram, _) = self.entry(raw)?;
                if !previous.is_empty() && previous.as_slice() >= gram {
                    return Err(Error::Corrupt("word dictionary gram order".into()));
                }
                previous.clear();
                previous.extend_from_slice(gram);
                let text = std::str::from_utf8(gram)
                    .map_err(|_| Error::Corrupt("word dictionary gram UTF-8".into()))?;
                let mut chars = text.chars();
                let Some(c) = chars.next() else { continue };
                let rest = chars.as_str();
                if c.is_alphanumeric() || !rest.chars().next().is_some_and(char::is_alphanumeric) {
                    continue;
                }
                if let Some(k) = pair_key(rest) {
                    pairs.push((k, (first + n as u64) as u32));
                }
            }
            first += count;
        }
        pairs.sort_unstable();
        let starts = InnerStarts {
            keys: pairs.iter().map(|p| p.0).collect(),
            entries: pairs.iter().map(|p| p.1).collect(),
        };
        let _ = self.inner_starts.set(starts);
        Ok(self.inner_starts.get().unwrap())
    }

    /// Record start and end of one token, relative to the record section.
    fn token_bounds(&self, token: u32) -> Result<(u64, u64)> {
        let mut offsets = [0u8; 8];
        self.read(self.header.off_offsets + u64::from(token) * 4, &mut offsets)?;
        let (start, end) = (
            u64::from(u32_at(&offsets, 0)),
            u64::from(u32_at(&offsets, 4)),
        );
        if start >= end || HEADER + end > self.header.off_offsets {
            return Err(Error::Corrupt("word dictionary token offsets".into()));
        }
        Ok((start, end))
    }

    fn token_text(&self, token: u32, out: &mut Vec<u8>) -> Result<()> {
        let (start, end) = self.token_bounds(token)?;
        out.resize((end - start).min(32) as usize, 0);
        self.read(HEADER + start, out)?;
        let mut at = 0;
        let len = varint(out, &mut at)? as usize;
        if (at + len) as u64 > end - start {
            return Err(Error::Corrupt("word dictionary token bounds".into()));
        }
        if at + len > out.len() {
            out.resize(at + len, 0);
            self.read(HEADER + start, out)?;
        }
        out.truncate(at + len);
        out.drain(..at);
        Ok(())
    }

    /// Tokens that start with `term`: a contiguous range of the sorted list.
    fn prefix_range(&self, term: &str) -> Result<std::ops::Range<u32>> {
        let t = term.as_bytes();
        let mut text = Vec::new();
        let mut search =
            |mut lo: u32, mut hi: u32, before: &dyn Fn(&[u8]) -> bool| -> Result<u32> {
                let mut level = 0;
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    let cached = self
                        .probes
                        .lock()
                        .ok()
                        .and_then(|p| p.get(&mid).map(|t| t.to_vec()));
                    match cached {
                        Some(t) => text = t,
                        None => {
                            self.token_text(mid, &mut text)?;
                            if level < CACHED_PROBE_LEVELS
                                && let Ok(mut p) = self.probes.lock()
                            {
                                p.insert(mid, text.as_slice().into());
                            }
                        }
                    }
                    level += 1;
                    if before(&text) {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                Ok(lo)
            };
        let tokens = self.header.tokens as u32;
        let start = search(0, tokens, &|s| s < t)?;
        let end = search(start, tokens, &|s| s.starts_with(t))?;
        Ok(start..end)
    }

    /// Candidate tokens for `term`: the intersection of its trigram token lists.
    /// `None`: the term stays on the trigram path because too many tokens
    /// remain. `Some(empty)`: no token, so no document in this run, contains it.
    /// Candidates are a superset; `term_slots` checks each token string exactly.
    fn plan(&self, term: &str) -> Result<Option<Vec<u32>>> {
        let Some(grams) = term_grams(term) else {
            return Ok(None);
        };
        let mut entries = Vec::with_capacity(grams.len());
        for g in &grams {
            match self.gram(g)? {
                Some(e) => entries.push(e),
                None => return Ok(Some(Vec::new())),
            }
        }
        entries.sort_by_key(|e| e.count);
        if entries[0].count > MAX_RAREST_GRAM_TOKENS {
            return Ok(None);
        }
        let mut tokens = Vec::new();
        self.gram_tokens(entries[0], &mut tokens)?;
        let mut other = Vec::new();
        for e in &entries[1..] {
            // Few candidates are cheaper to check as strings than another list.
            if tokens.len() <= 8 || u64::from(e.count) > 64 * tokens.len() as u64 {
                break;
            }
            self.gram_tokens(*e, &mut other)?;
            tokens.retain(|t| other.binary_search(t).is_ok());
        }
        Ok((tokens.len() as u32 <= MAX_TERM_TOKENS).then_some(tokens))
    }

    fn gram_tokens(&self, e: GramEntry, out: &mut Vec<u32>) -> Result<()> {
        let mut bytes = vec![0u8; e.len as usize];
        self.read(self.header.off_gram_postings + e.offset, &mut bytes)?;
        let mut at = 0;
        out.clear();
        read_sorted(&bytes, &mut at, u64::from(e.count), self.header.tokens, out)?;
        if at != bytes.len() {
            return Err(Error::Corrupt("word dictionary gram posting length".into()));
        }
        Ok(())
    }

    /// Sorted, unique slots of this run whose folded title or text matches
    /// `term` under `mode`, given the candidate tokens from `plan_for`.
    pub(crate) fn term_slots(
        &self,
        term: &str,
        plan: &Plan,
        cancel: Option<&crate::CancelToken>,
        mode: crate::Match,
    ) -> Result<Vec<u32>> {
        let mut slots = Vec::new();
        let mut record = Vec::new();
        for (n, &t) in plan.tokens.iter().enumerate() {
            if n % 64 == 0 {
                crate::cancel::check(cancel)?;
            }
            let (start, end) = self.token_bounds(t)?;
            record.resize((end - start) as usize, 0);
            self.read(HEADER + start, &mut record)?;
            self.record_slots(&record, term, mode, false, &mut slots)?;
        }
        let mut offsets = Vec::new();
        let mut first = plan.range.start;
        while first < plan.range.end {
            crate::cancel::check(cancel)?;
            let last = plan.range.end.min(first + RANGE_TOKENS);
            offsets.resize((last - first + 1) as usize * 4, 0);
            self.read(self.header.off_offsets + u64::from(first) * 4, &mut offsets)?;
            let at = |n: u32| u64::from(u32_at(&offsets, (n - first) as usize * 4));
            if at(last) > self.header.off_offsets - HEADER {
                return Err(Error::Corrupt("word dictionary token offsets".into()));
            }
            let mut n = first;
            while n < last {
                // A window of whole records; one record may exceed it.
                let mut m = n + 1;
                while m < last && at(m + 1).saturating_sub(at(n)) <= RANGE_WINDOW {
                    m += 1;
                }
                if (n..m).any(|k| at(k) >= at(k + 1)) {
                    return Err(Error::Corrupt("word dictionary token offsets".into()));
                }
                record.resize((at(m) - at(n)) as usize, 0);
                self.read(HEADER + at(n), &mut record)?;
                for k in n..m {
                    let r = &record[(at(k) - at(n)) as usize..(at(k + 1) - at(n)) as usize];
                    self.record_slots(r, term, mode, true, &mut slots)?;
                }
                n = m;
            }
            first = last;
        }
        slots.sort_unstable();
        slots.dedup();
        Ok(slots)
    }

    /// Adds one token record's slots when its text matches. A token is a
    /// whitespace-free run of the folded text, so word boundaries inside it
    /// are exact for every mode. Range tokens must start with the term.
    fn record_slots(
        &self,
        record: &[u8],
        term: &str,
        mode: crate::Match,
        in_range: bool,
        slots: &mut Vec<u32>,
    ) -> Result<()> {
        let mut at = 0;
        let len = varint(record, &mut at)? as usize;
        let text = record
            .get(at..at + len)
            .ok_or_else(|| Error::Corrupt("word dictionary token bounds".into()))?;
        let Ok(token) = std::str::from_utf8(text) else {
            return Err(Error::Corrupt("word dictionary token UTF-8".into()));
        };
        at += len;
        if in_range && !token.starts_with(term) {
            return Err(Error::Corrupt("word dictionary token order".into()));
        }
        if !token.contains(term) || !crate::index::term_in(token, term, mode) {
            return Ok(());
        }
        let df = varint(record, &mut at)?;
        if df == 0 || df > self.header.binding.slots {
            return Err(Error::Corrupt("word dictionary document frequency".into()));
        }
        read_sorted(record, &mut at, df, self.header.binding.slots, slots)?;
        if at != record.len() {
            return Err(Error::Corrupt("word dictionary token record length".into()));
        }
        Ok(())
    }
}

/// Build from the run's own checked documents and publish atomically,
/// with bounded memory.
pub(crate) fn build(index: &DiskIndex, path: &Path, binding: Binding) -> Result<WordBuildStats> {
    super::words_build::build(
        index,
        path,
        binding,
        super::words_build::SORT_BUDGET,
        |_, _| {},
    )
}

/// Reference builder that holds the whole run in memory. Tests compare the
/// bounded builder against it byte for byte.
#[cfg(test)]
pub(crate) fn build_in_memory(
    index: &DiskIndex,
    path: &Path,
    binding: Binding,
) -> Result<WordBuildStats> {
    if binding.slots != index.len() as u64 {
        return Err(Error::Invalid("word dictionary slot binding".into()));
    }
    let mut stats = WordBuildStats::default();
    let mut words: HashMap<String, Vec<u32>> = HashMap::new();
    let mut folded = String::new();
    for id in 0..index.len() as u32 {
        if index.deleted(id) {
            continue;
        }
        let stored = index.read_document(id)?;
        stats.documents += 1;
        for field in [&stored.document.title, &stored.document.text] {
            crate::index::fold_into(field, &mut folded);
            for token in folded.split_whitespace() {
                let slots = words.entry_ref_or_insert(token);
                if slots.last() != Some(&id) {
                    slots.push(id);
                    stats.word_postings += 1;
                }
            }
        }
    }
    let mut tokens: Vec<(String, Vec<u32>)> = words.into_iter().collect();
    tokens.sort_unstable_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    stats.tokens = tokens.len() as u64;

    let mut records = Vec::new();
    let mut offsets = Vec::with_capacity((tokens.len() + 1) * 4);
    let mut grams: BTreeMap<Vec<u8>, Vec<u32>> = BTreeMap::new();
    for (t, (text, slots)) in tokens.iter().enumerate() {
        offsets.extend_from_slice(
            &u32::try_from(records.len())
                .map_err(|_| Error::Invalid("word dictionary size".into()))?
                .to_le_bytes(),
        );
        put_varint(&mut records, text.len() as u64);
        records.extend_from_slice(text.as_bytes());
        put_varint(&mut records, slots.len() as u64);
        put_sorted(&mut records, slots);
        for g in token_grams(text) {
            grams.entry(g.into_bytes()).or_default().push(t as u32);
        }
    }
    offsets.extend_from_slice(
        &u32::try_from(records.len())
            .map_err(|_| Error::Invalid("word dictionary size".into()))?
            .to_le_bytes(),
    );
    drop(tokens);
    let mut gram_postings = Vec::new();
    let mut directory = Vec::with_capacity(grams.len() * GRAM_ENTRY as usize);
    for (gram, list) in &grams {
        if gram.len() > MAX_GRAM_BYTES {
            return Err(Error::Invalid("word dictionary gram width".into()));
        }
        let start = gram_postings.len() as u64;
        put_sorted(&mut gram_postings, list);
        stats.gram_postings += list.len() as u64;
        let mut entry = [0u8; GRAM_ENTRY as usize];
        entry[0] = gram.len() as u8;
        entry[1..1 + gram.len()].copy_from_slice(gram);
        entry[16..24].copy_from_slice(&start.to_le_bytes());
        entry[24..28].copy_from_slice(
            &u32::try_from(gram_postings.len() as u64 - start)
                .map_err(|_| Error::Invalid("word dictionary gram list".into()))?
                .to_le_bytes(),
        );
        entry[28..32].copy_from_slice(&(list.len() as u32).to_le_bytes());
        directory.extend_from_slice(&entry);
    }
    stats.grams = grams.len() as u64;
    drop(grams);

    let off_offsets = HEADER + records.len() as u64;
    let off_gram_postings = off_offsets + offsets.len() as u64;
    let off_gram_directory = off_gram_postings + gram_postings.len() as u64;
    let mut fences = Vec::with_capacity(directory.len() / CHUNK as usize + FENCE_ENTRY as usize);
    for chunk in directory.chunks(GRAM_ENTRY as usize * CHUNK as usize) {
        let mut fence = [0u8; FENCE_ENTRY as usize];
        fence[..1 + MAX_GRAM_BYTES].copy_from_slice(&chunk[..1 + MAX_GRAM_BYTES]);
        fences.extend_from_slice(&fence);
    }
    let data_end = off_gram_directory + directory.len() as u64 + fences.len() as u64;

    let mut table = Vec::new();
    let mut block = Vec::with_capacity(BLOCK as usize);
    for section in [&records, &offsets, &gram_postings, &directory, &fences] {
        let mut rest: &[u8] = section;
        while !rest.is_empty() {
            let take = (BLOCK as usize - block.len()).min(rest.len());
            block.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if block.len() == BLOCK as usize {
                table.extend_from_slice(&crc(&block).to_le_bytes());
                block.clear();
            }
        }
    }
    if !block.is_empty() {
        table.extend_from_slice(&crc(&block).to_le_bytes());
    }

    let mut h = [0u8; HEADER as usize];
    h[..8].copy_from_slice(MAGIC);
    h[8..12].copy_from_slice(&VERSION.to_le_bytes());
    h[12..16].copy_from_slice(&(BLOCK as u32).to_le_bytes());
    h[16..24].copy_from_slice(&binding.run.to_le_bytes());
    h[24..32].copy_from_slice(&binding.end.to_le_bytes());
    h[32..36].copy_from_slice(&binding.checksum.to_le_bytes());
    h[40..48].copy_from_slice(&binding.sequence.to_le_bytes());
    h[48..56].copy_from_slice(&binding.slots.to_le_bytes());
    h[56..64].copy_from_slice(&stats.tokens.to_le_bytes());
    h[64..72].copy_from_slice(&stats.grams.to_le_bytes());
    h[72..80].copy_from_slice(&HEADER.to_le_bytes());
    h[80..88].copy_from_slice(&off_offsets.to_le_bytes());
    h[88..96].copy_from_slice(&off_gram_postings.to_le_bytes());
    h[96..104].copy_from_slice(&off_gram_directory.to_le_bytes());
    h[104..112].copy_from_slice(&data_end.to_le_bytes());
    h[112..116].copy_from_slice(&crc(&table).to_le_bytes());
    let header_crc = crc(&h[..124]);
    h[124..128].copy_from_slice(&header_crc.to_le_bytes());

    // Same scratch name family that strict open already removes.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stem = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.split_once('.'))
        .map(|(stem, _)| stem.to_owned())
        .ok_or_else(|| Error::Invalid("word dictionary path".into()))?;
    let temporary = path.with_file_name(format!(
        "{stem}.build-{}-{}-0",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let result = (|| -> Result<()> {
        let mut output = std::io::BufWriter::new(
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?,
        );
        output.write_all(&h)?;
        for section in [
            &records,
            &offsets,
            &gram_postings,
            &directory,
            &fences,
            &table,
        ] {
            output.write_all(section)?;
        }
        let file = output.into_inner().map_err(|e| Error::Io(e.into_error()))?;
        file.sync_all()?;
        drop(file);
        #[cfg(test)]
        if let Some(marker) = std::env::var_os("FDB_TEST_WORDS_MARKER") {
            std::fs::write(marker, "temporary")?;
            loop {
                std::thread::park();
            }
        }
        std::fs::rename(&temporary, path)?;
        crate::manifest::sync_dir(path.parent().unwrap_or(Path::new(".")))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result?;
    stats.bytes = data_end + table.len() as u64;
    Ok(stats)
}

#[cfg(test)]
trait EntryRef {
    fn entry_ref_or_insert(&mut self, key: &str) -> &mut Vec<u32>;
}
#[cfg(test)]
impl EntryRef for HashMap<String, Vec<u32>> {
    fn entry_ref_or_insert(&mut self, key: &str) -> &mut Vec<u32> {
        if !self.contains_key(key) {
            self.insert(key.to_owned(), Vec::new());
        }
        self.get_mut(key).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Database, Document, Guard, Key, Mutation, Query};
    use std::collections::BTreeMap;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn put(id: &str, text: &str) -> Mutation {
        Mutation::Put {
            document: Document {
                key: Key::new("shared", "files", id),
                title: String::new(),
                text: text.into(),
                fields: BTreeMap::new(),
                links: vec![],
            },
            guard: Guard::Any,
        }
    }
    fn ids(db: &Database, text: &str) -> Vec<String> {
        let mut q = Query::new("shared");
        q.collection = Some("files".into());
        q.text = text.into();
        q.limit = 100;
        db.search(&crate::model::exact_count(&q))
            .unwrap()
            .hits
            .into_iter()
            .map(|d| d.key.id)
            .collect()
    }

    #[test]
    #[ignore = "subprocess helper, started by process_kill_during_build"]
    fn build_child() {
        let path = std::env::var_os("FDB_TEST_WORDS_ROOT").unwrap();
        let mut db = Database::open(path).unwrap();
        db.prepare_word_indexes().unwrap();
        unreachable!("the parent kills this process before publication");
    }

    #[test]
    fn process_kill_during_build_leaves_trigram_path_and_cleans_scratch() {
        let dir = std::env::temp_dir().join(format!("siftwake-words-kill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut db = Database::open(&dir).unwrap();
            db.commit_owned(vec![
                put("a", "kendisine çıkacağını"),
                put("b", "kendisi gelmedi"),
            ])
            .unwrap();
            db.flush().unwrap();
        }
        let marker = dir.join("stage.marker");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "segment::words::tests::build_child", "--ignored"])
            .env("FDB_TEST_WORDS_ROOT", &dir)
            .env("FDB_TEST_WORDS_MARKER", &marker)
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
        let names = || -> Vec<String> {
            std::fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        };
        assert!(
            names().iter().any(|n| n.contains(".build-")),
            "scratch file expected"
        );
        assert!(!names().iter().any(|n| n.ends_with(".words.idx")));
        let mut db = Database::open(&dir).unwrap();
        assert!(
            !names().iter().any(|n| n.contains(".build-")),
            "open removes scratch"
        );
        assert_eq!(db.word_index_bytes(), 0);
        assert_eq!(ids(&db, "kendisine çıkacağ"), vec!["a"]);
        db.prepare_word_indexes().unwrap();
        drop(db);
        let db = Database::open(&dir).unwrap();
        assert!(db.word_index_bytes() > 0);
        assert_eq!(ids(&db, "kendisine çıkacağ"), vec!["a"]);
        assert_eq!(ids(&db, "kendi"), vec!["a", "b"]);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
