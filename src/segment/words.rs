//! Word dictionary (SWWRD007) for one immutable run. Commits and merges write
//! it with the words, their slot lists and counts only; maintenance builds a
//! complete one with the gram lists.
//!
//! Words are stored in blocks of `WORDS_PER_BLOCK`, front-coded against the
//! previous word of the block; the first word of a block is whole, so a block
//! decodes on its own. Each word carries the byte length of its slot list.
//! The slot lists (`slot_lists.rs`) sit in their own section in word order, and one table
//! entry per block gives the block's text offset and its first slot list.
//! Word-only reads (searches by text, gram builds) never touch slot lists. The
//! last section says how often each word is in each document (`counts.rs`);
//! only merges and searches by relevance read it. A fence table holds the first gram of every 128-entry
//! directory chunk, so one positional read finds a gram. Other versions are
//! ignored and rebuilt.
//!
//! The file is a disposable cache. It is bound to the manifest identity of
//! its run and never replaces source or index validation. A missing, stale or
//! unreadable header simply leaves the run on the existing trigram path.
//!
//! A word is a maximal run of letters and digits (`char::is_alphanumeric`)
//! of the folded title or text. The dictionary stores each word once with its
//! sorted slot list, plus a trigram index over the words themselves. It
//! answers only terms made of letters and digits: such a term starts a word
//! (Prefix) exactly when some word starts with it, is a word (Word) when some
//! word equals it, and occurs in the text (Substring) exactly when it occurs
//! inside one word. Any other term stays on the trigram path.
use super::{DiskIndex, Error, File, Path, Result, RunFile, counts, read_at, slot_lists};
use crate::format::crc;
#[cfg(test)]
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) mod relevance;

pub(super) const MAGIC: &[u8; 8] = b"SWWRD007";
pub(super) const VERSION: u32 = 7;
/// Words per front-coded block.
pub(super) const WORDS_PER_BLOCK: u32 = 16;
/// Block table entry: text offset and slot-list offset, u32 each.
pub(super) const BLOCK_ENTRY: u64 = 8;
/// Header flag (bytes 36..40): the file holds the gram lists over its words.
pub(super) const FLAG_GRAMS: u32 = 1;
pub(super) const BLOCK: u64 = 64 * 1024;
pub(super) const HEADER: u64 = 128;
pub(super) const GRAM_ENTRY: u64 = 32;
pub(super) const FENCE_ENTRY: u64 = 16;
pub(super) const CHUNK: u64 = 128;
pub(super) const MAX_GRAM_BYTES: usize = 12;
pub(crate) const SUFFIX: &str = "words.idx";
/// Gram lists over a dictionary's words, built by maintenance for a
/// dictionary written without them (commits and merges).
pub(crate) const GRAMS_SUFFIX: &str = "grams.idx";
pub(super) const GRAMS_MAGIC: &[u8; 8] = b"SWGRM001";
pub(super) const GRAMS_VERSION: u32 = 1;
/// A term whose rarest trigram names more dictionary tokens stays on the
/// existing trigram/early-exit path.
pub(crate) const MAX_TERM_TOKENS: u32 = 4096;
/// The same for a search that has read documents for little (`late_plan`).
const LATE_TOKENS: u32 = 65536;
/// The rarest trigram list is decoded for planning only up to this length.
const MAX_RAREST_GRAM_TOKENS: u32 = 65536;
/// A first page for a single dictionary term uses the dictionary only when at
/// most this many candidate tokens remain; broader terms keep early exit, and
/// go to the dictionary once that reads many documents for little (`Late`).
pub(crate) const FIRST_PAGE_SINGLE_TOKENS: u32 = 64;
/// Word and prefix plans read the words that start with the term in one
/// pass; a first page uses the dictionary while their records stay below
/// this size.
pub(crate) const FIRST_PAGE_RANGE_BYTES: u64 = 64 * 1024;
/// Token texts met in the first levels of the prefix-range search are kept;
/// every search passes through them.
const CACHED_PROBE_LEVELS: u32 = 10;
/// Token records read per pass over a prefix range.
const RANGE_WINDOW: u64 = 256 * 1024;
const RANGE_TOKENS: u32 = 4096;
/// Scattered candidate tokens at most this many ids apart share one offsets
/// read, and records at most this many bytes apart share one record read.
const SCATTER_ID_GAP: u32 = 1024;
const SCATTER_BYTE_GAP: u64 = 4 * 1024;

/// Prefix-range searches finish in one window once at most this many
/// tokens remain.
const WINDOW_TOKENS: u32 = 128;
const WINDOW_BLOCKS: u32 = WINDOW_TOKENS / WORDS_PER_BLOCK;
/// Word-text bytes per prefix-range window, and windows per search.
const PROBE_WINDOW: u64 = 32 * 1024;
const PROBE_WINDOWS: u32 = 4;

/// Words of consecutive blocks, decoded by `WordIndex::decode`.
#[derive(Default)]
pub(crate) struct Decoded {
    /// Id of the first word.
    first: u32,
    text: Vec<u8>,
    /// End of each word in `text`.
    ends: Vec<u32>,
    /// Slot-list start of each word, then the end of the last one, relative
    /// to the slot-list section.
    postings: Vec<u64>,
    /// Table entries and text of the loaded blocks, from block `block`.
    table: Vec<u8>,
    raw: Vec<u8>,
    block: u32,
}

/// Outcome of one `window_bound`.
enum Window {
    /// The first block did not fit the window.
    Empty,
    Found(u32),
    /// Every loaded word is before; the search goes on from here.
    Continue(u32),
}

impl Decoded {
    fn text_at(&self, b: u32) -> u64 {
        u64::from(u32_at(&self.table, b as usize * BLOCK_ENTRY as usize))
    }
    fn post_at(&self, b: u32) -> u64 {
        u64::from(u32_at(&self.table, b as usize * BLOCK_ENTRY as usize + 4))
    }
    fn len(&self) -> u32 {
        self.ends.len() as u32
    }
    /// Id after the last decoded word.
    fn end(&self) -> u32 {
        self.first + self.len()
    }
    fn word(&self, k: u32) -> &[u8] {
        let k = k as usize;
        let start = if k == 0 { 0 } else { self.ends[k - 1] as usize };
        &self.text[start..self.ends[k] as usize]
    }
    fn posting(&self, k: u32) -> (u64, u64) {
        (self.postings[k as usize], self.postings[k as usize + 1])
    }
}

/// What a search takes from the dictionary.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Need {
    /// Every match, at once.
    All,
    /// Matches in record order, until the page is full.
    First,
    /// Whether records met in another order match.
    Probe,
}

/// The part of one word's slot list that is not read yet.
#[derive(Debug)]
pub(crate) struct Rest {
    /// Its span in the slot lists; at the start, with the count in front.
    at: u64,
    end: u64,
    /// Slots of the whole list, once known, and those left.
    count: Option<usize>,
    left: usize,
    /// The lowest the next slot can be.
    low: u32,
    /// Bytes to read next.
    window: u64,
}
/// A first page mostly ends within the first bytes of a list.
const FIRST_WINDOW: u64 = 1024;
const LAST_WINDOW: u64 = 64 * 1024;
/// Slots taken from a list at a time.
const PART_SLOTS: usize = 16 * 1024;
/// A block of `BLOCK` slots takes less: its form and a varint for each.
const BLOCK_BYTES: usize = 1 + 5 * super::counts::BLOCK;

/// Candidate words for one query term.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    /// Sorted word ids from the trigram plan (substring plans only).
    pub(crate) tokens: Vec<u32>,
    /// Words that start with the term (prefix), or the word equal to it
    /// (word). Word and prefix plans only.
    pub(crate) range: std::ops::Range<u32>,
    /// Slot-list bytes of `range`.
    pub(crate) range_bytes: u64,
    /// Slot-list span of the one word of a word plan: read without decoding
    /// its block again.
    exact: Option<(u64, u64)>,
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
    /// The slot list of a term that is one whole word, to read bit by bit.
    pub(crate) fn one_list(&self) -> Option<Rest> {
        self.exact.map(|(at, end)| Rest {
            at,
            end,
            count: None,
            left: 0,
            low: 0,
            window: FIRST_WINDOW,
        })
    }
    /// Whether a single-term first page should use the dictionary instead of
    /// the trigram path's early exit.
    pub(crate) fn fits_first_page(&self) -> bool {
        if self.boundary {
            self.range_bytes <= FIRST_PAGE_RANGE_BYTES
        } else {
            self.tokens.len() <= FIRST_PAGE_SINGLE_TOKENS as usize
        }
    }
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
    /// The gram lists are present; without them substring and one-character
    /// plans are left to the trigram path.
    grams_built: bool,
    /// Checksum of the block table: the dictionary's identity for a gram file.
    table_crc: u32,
    tokens: u64,
    grams: u64,
    /// Slot lists run from `HEADER` to `off_text`, front-coded word blocks
    /// to `off_blocks`, and the block table to `off_gram_postings`.
    off_text: u64,
    off_blocks: u64,
    off_gram_postings: u64,
    off_gram_directory: u64,
    /// Count records from here to `off_starts`, their starts to `off_best`,
    /// the best scores to `off_lengths`, length codes to `data_end`.
    off_counts: u64,
    off_starts: u64,
    off_best: u64,
    off_lengths: u64,
    data_end: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GramEntry {
    offset: u64,
    len: u32,
    pub(crate) count: u32,
}

type Decision = (Vec<String>, Need, crate::Match, Vec<bool>);
const DECISIONS: usize = 16;

/// One word, once it was read.
type Probe = std::sync::OnceLock<Box<[u8]>>;

pub(crate) struct WordIndex {
    file: RunFile,
    view: super::mapped::LazyView,
    header: Header,
    crcs: Vec<u32>,
    checked: Checked,
    /// Recent per-query choices, so verification reuses the candidate
    /// generator's planning. A miss recomputes the same deterministic result.
    decisions: std::sync::Mutex<Vec<Decision>>,
    /// First gram of each directory chunk, read and checked on first use.
    fences: std::sync::OnceLock<Vec<Box<[u8]>>>,
    /// Words of the top levels of a search over the whole dictionary: those
    /// after the one at `n` are at `2n` and `2n + 1`.
    probes: std::sync::OnceLock<Box<[Probe]>>,
    /// Length codes of every slot, once a search by relevance read them all.
    lengths: std::sync::OnceLock<Box<[u16]>>,
    /// Gram lists in their own file, for a dictionary without them.
    gram_file: Option<GramFile>,
    /// `file` denies writers itself.
    denies_writers: bool,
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

/// `varint` for the word scan, where almost every value is one byte.
#[inline(always)]
fn short_varint(bytes: &[u8], at: &mut usize) -> Result<u64> {
    match bytes.get(*at) {
        Some(&b) if b < 0x80 => {
            *at += 1;
            Ok(u64::from(b))
        }
        _ => varint(bytes, at),
    }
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
    if count == 0 {
        return Ok(());
    }
    let bounds = || Error::Corrupt("word dictionary posting bounds".into());
    // Every value takes at least one byte: a larger count is corrupt.
    if count > (bytes.len().saturating_sub(*at)) as u64 {
        return Err(Error::Corrupt("word dictionary varint bounds".into()));
    }
    let mut value = varint(bytes, at)?;
    if value >= limit {
        return Err(bounds());
    }
    let start = out.len();
    out.resize(start + count as usize, 0);
    out[start] = value as u32;
    let mut pos = *at;
    for slots in out[start + 1..].chunks_mut(8) {
        // Dense lists: eight one-byte gaps at once. Everything else, errors
        // included, is left to the loop below.
        if let (Ok(slots), Some(gaps)) = (
            <&mut [u32; 8]>::try_from(&mut *slots),
            bytes.get(pos..).and_then(|b| b.first_chunk::<8>()),
        ) {
            const ONES: u64 = 0x0101_0101_0101_0101;
            let word = u64::from_le_bytes(*gaps);
            // No byte of 128 or more, and none that is zero.
            let short = (word | word.wrapping_sub(ONES)) & (ONES << 7) == 0;
            let sum: u64 = gaps.iter().map(|&g| u64::from(g)).sum();
            if short && value.saturating_add(sum) < limit {
                for (slot, &gap) in slots.iter_mut().zip(gaps) {
                    value += u64::from(gap);
                    *slot = value as u32;
                }
                pos += 8;
                continue;
            }
        }
        for slot in slots {
            // Most gaps fit one byte.
            let gap = match bytes.get(pos) {
                Some(&b) if b < 0x80 => {
                    pos += 1;
                    u64::from(b)
                }
                _ => {
                    *at = pos;
                    let gap = varint(bytes, at)?;
                    pos = *at;
                    gap
                }
            };
            if gap == 0 {
                return Err(Error::Corrupt("word dictionary posting order".into()));
            }
            // `value < limit`, so a sum past `u64::MAX` is out of bounds too.
            value = value.saturating_add(gap);
            if value >= limit {
                return Err(bounds());
            }
            *slot = value as u32;
        }
    }
    *at = pos;
    Ok(())
}

/// Keeps the values of sorted `tokens` that are in the sorted list of
/// `count` values encoded in `bytes` as by `put_sorted`. The list is
/// decoded in step with `tokens` and only up to the first value past the
/// last one; a fully decoded list must fill `bytes` exactly.
fn retain_sorted(bytes: &[u8], count: u64, limit: u64, tokens: &mut Vec<u32>) -> Result<()> {
    let bounds = || Error::Corrupt("word dictionary posting bounds".into());
    if count == 0 || count > bytes.len() as u64 {
        return Err(Error::Corrupt("word dictionary varint bounds".into()));
    }
    let Some(&last) = tokens.last() else {
        return Ok(());
    };
    let mut at = 0;
    let mut value = varint(bytes, &mut at)?;
    if value >= limit {
        return Err(bounds());
    }
    let (mut read, mut kept) = (0, 0);
    let mut decoded = 1;
    loop {
        // Candidates below the list value are not in the list.
        while read < tokens.len() && u64::from(tokens[read]) < value {
            read += 1;
        }
        if read == tokens.len() {
            break;
        }
        if u64::from(tokens[read]) == value {
            tokens[kept] = tokens[read];
            kept += 1;
            read += 1;
        }
        if value >= u64::from(last) || decoded == count {
            break;
        }
        // Eight one-byte gaps that end before the next candidate are passed
        // at once. An end exists: `value` is below the last candidate.
        if let Some(&next) = tokens.get(read) {
            while count - decoded > 8
                && let Some(gaps) = bytes.get(at..).and_then(|b| b.first_chunk::<8>())
            {
                const ONES: u64 = 0x0101_0101_0101_0101;
                const EVEN: u64 = 0x00ff_00ff_00ff_00ff;
                let word = u64::from_le_bytes(*gaps);
                let short = (word | word.wrapping_sub(ONES)) & (ONES << 7) == 0;
                let pairs = (word & EVEN) + (word >> 8 & EVEN);
                let sum = pairs.wrapping_mul(0x0001_0001_0001_0001) >> 48;
                if !short || value + sum >= u64::from(next) {
                    break;
                }
                value += sum;
                at += 8;
                decoded += 8;
            }
        }
        let gap = match bytes.get(at) {
            Some(&b) if b < 0x80 => {
                at += 1;
                u64::from(b)
            }
            _ => varint(bytes, &mut at)?,
        };
        if gap == 0 {
            return Err(Error::Corrupt("word dictionary posting order".into()));
        }
        value = value.saturating_add(gap);
        if value >= limit {
            return Err(bounds());
        }
        decoded += 1;
    }
    if decoded == count && at != bytes.len() {
        return Err(Error::Corrupt("word dictionary gram posting length".into()));
    }
    tokens.truncate(kept);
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

/// Whether every slot is above the one before it. Whole chunks without an
/// early end: the compiler makes that a vector loop, and one compare at a time
/// took up to a third of a common word's search, by where its code lay.
fn ascending(slots: &[u32]) -> bool {
    let next = slots.get(1..).unwrap_or_default();
    (slots.chunks(256).zip(next.chunks(256)))
        .all(|(a, b)| a.iter().zip(b).fold(true, |all, (a, b)| all & (a < b)))
}

/// Sorts `slots`, all below `limit`, and drops the repeated ones. Many lists
/// of common words together hold most slots: marking them in a bitset, which
/// then takes no more memory than `slots` do, costs far less than a sort.
fn sort_slots(slots: &mut Vec<u32>, limit: usize) {
    if ascending(slots) {
        return;
    }
    if slots.len() < limit / 32 {
        slots.sort_unstable();
        slots.dedup();
        return;
    }
    let mut bits = vec![0u64; limit.div_ceil(64)];
    for slot in slots.drain(..) {
        bits[slot as usize / 64] |= 1 << (slot % 64);
    }
    for (n, mut word) in bits.into_iter().enumerate() {
        while word != 0 {
            slots.push(n as u32 * 64 + word.trailing_zeros());
            word &= word - 1;
        }
    }
}

/// Words of a folded field: maximal runs of letters and digits.
pub(super) fn words_of(folded: &str) -> impl Iterator<Item = &str> {
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
}

pub(super) fn token_grams(token: &str) -> Vec<String> {
    crate::index::grams(token).into_iter().collect()
}

/// Whether a directory chunk from gram `first` up to `next` may hold one that
/// is a character and then `pair`.
fn may_end_with(first: &[u8], next: Option<&[u8]>, pair: &[u8]) -> bool {
    // The bytes of the first character.
    let lead = |gram: &[u8]| 1 + gram[1..].iter().take_while(|&&b| b & 0xc0 == 0x80).count();
    let own = &first[..lead(first)];
    // `first` <= own character + pair
    let from = first[own.len()..] <= *pair;
    match next {
        Some(next) if next.starts_with(own) => from && next[own.len()..] > *pair,
        // Other first characters lie between them.
        _ => true,
    }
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
        let (file, denies_writers) = super::open_read_only(path)?;
        let mut words = Self::from_file(path, file, binding)?;
        words.denies_writers = denies_writers;
        Ok(words)
    }
    /// The file at `path`, which did not load, is damaged (`damaged_cache`).
    pub(crate) fn damaged_file(path: &Path, binding: Binding) -> bool {
        super::damaged_cache(path, MAGIC, VERSION, HEADER as usize, binding)
    }
    /// `load` from an open handle with read access that denies other writers.
    /// `path` as for `RunFile::new`.
    pub(crate) fn from_file(path: &Path, file: File, binding: Binding) -> Result<Self> {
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
        let flags = u32_at(&h, 36);
        if flags & !FLAG_GRAMS != 0 {
            return Err(Error::Corrupt("word dictionary flags".into()));
        }
        let (tokens, slots, data_end) = (u64_at(&h, 56), u64_at(&h, 48), u64_at(&h, 104));
        // Sizes that do not fit give 0, which `ordered` refuses.
        let before = |end: u64, len: Option<u64>| len.and_then(|l| end.checked_sub(l)).unwrap_or(0);
        let off_lengths = before(data_end, slots.checked_mul(2));
        let off_best = before(off_lengths, Some(tokens));
        let starts = tokens.div_ceil(counts::GROUP).checked_add(1);
        let off_starts = before(off_best, starts.and_then(|n| n.checked_mul(4)));
        let header = Header {
            grams_built: flags & FLAG_GRAMS != 0,
            table_crc: u32_at(&h, 112),
            binding: Binding {
                run: u64_at(&h, 16),
                end: u64_at(&h, 24),
                checksum: u32_at(&h, 32),
                sequence: u64_at(&h, 40),
                slots,
            },
            tokens,
            grams: u64_at(&h, 64),
            off_text: u64_at(&h, 72),
            off_blocks: u64_at(&h, 80),
            off_gram_postings: u64_at(&h, 88),
            off_gram_directory: u64_at(&h, 96),
            off_counts: u64_at(&h, 116),
            off_starts,
            off_best,
            off_lengths,
            data_end,
        };
        if header.binding != binding {
            return Err(Error::Corrupt("word dictionary run binding".into()));
        }
        if !header.grams_built && header.grams != 0 {
            return Err(Error::Corrupt("word dictionary gram flag".into()));
        }
        let table = header
            .tokens
            .div_ceil(u64::from(WORDS_PER_BLOCK))
            .checked_add(1)
            .and_then(|n| n.checked_mul(BLOCK_ENTRY));
        let ordered = header.tokens < u64::from(u32::MAX)
            && HEADER <= header.off_text
            && header.off_text <= header.off_blocks
            && table.and_then(|t| header.off_blocks.checked_add(t))
                == Some(header.off_gram_postings)
            && header.off_gram_postings <= header.off_gram_directory
            && header
                .grams
                .checked_mul(GRAM_ENTRY)
                .and_then(|d| d.checked_add(header.grams.div_ceil(CHUNK) * FENCE_ENTRY))
                .and_then(|d| header.off_gram_directory.checked_add(d))
                == Some(header.off_counts)
            && header.off_counts <= header.off_starts
            && header.off_starts - header.off_counts <= u64::from(u32::MAX)
            && header.binding.slots <= counts::MAX_SLOTS
            && header.off_text - HEADER <= u64::from(u32::MAX)
            && header.off_blocks - header.off_text <= u64::from(u32::MAX);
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
            file: RunFile::new(path, file)?,
            view: Default::default(),
            header,
            crcs,
            checked: unchecked(blocks),
            decisions: std::sync::Mutex::new(Vec::new()),
            fences: std::sync::OnceLock::new(),
            probes: Default::default(),
            lengths: std::sync::OnceLock::new(),
            gram_file: None,
            denies_writers: true,
            bytes: size,
        })
    }

    pub(crate) fn cached_decision(
        &self,
        terms: &[String],
        need: Need,
        mode: crate::Match,
    ) -> Option<Vec<bool>> {
        let cache = self.decisions.lock().ok()?;
        cache
            .iter()
            .find(|(t, l, m, _)| t.as_slice() == terms && *l == need && *m == mode)
            .map(|(_, _, _, covered)| covered.clone())
    }
    pub(crate) fn remember_decision(
        &self,
        terms: &[String],
        need: Need,
        mode: crate::Match,
        covered: &[bool],
    ) {
        if let Ok(mut cache) = self.decisions.lock() {
            if cache
                .iter()
                .any(|(t, l, m, _)| t.as_slice() == terms && *l == need && *m == mode)
            {
                return;
            }
            if cache.len() == DECISIONS {
                cache.remove(0);
            }
            cache.push((terms.to_vec(), need, mode, covered.to_vec()));
        }
    }

    /// Mapped or positional read; every touched data block is CRC-checked
    /// once per handle.
    fn read(&self, offset: u64, buffer: &mut [u8]) -> Result<()> {
        checked_read(
            &self.file,
            &self.view,
            &self.crcs,
            &self.checked,
            self.header.data_end,
            offset,
            buffer,
        )
    }

    /// Gram section layout (count, postings offset, directory offset) and
    /// reads: this file's, or the attached gram file's.
    fn gram_layout(&self) -> (u64, u64, u64) {
        match (&self.gram_file, self.header.grams_built) {
            (Some(g), false) => (g.grams, g.off_postings, g.off_directory),
            _ => (
                self.header.grams,
                self.header.off_gram_postings,
                self.header.off_gram_directory,
            ),
        }
    }
    fn gram_read(&self, offset: u64, buffer: &mut [u8]) -> Result<()> {
        match (&self.gram_file, self.header.grams_built) {
            (Some(g), false) => g.read(offset, buffer),
            _ => self.read(offset, buffer),
        }
    }
    fn fence_cell(&self) -> &std::sync::OnceLock<Vec<Box<[u8]>>> {
        match (&self.gram_file, self.header.grams_built) {
            (Some(g), false) => &g.fences,
            _ => &self.fences,
        }
    }

    fn fences(&self) -> Result<&[Box<[u8]>]> {
        let cell = self.fence_cell();
        if let Some(f) = cell.get() {
            return Ok(f);
        }
        let (grams, _, directory) = self.gram_layout();
        let count = grams.div_ceil(CHUNK);
        let mut bytes = vec![0u8; (count * FENCE_ENTRY) as usize];
        self.gram_read(directory + grams * GRAM_ENTRY, &mut bytes)?;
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
        let _ = cell.set(fences);
        Ok(cell.get().unwrap())
    }

    /// One positional read: the fence picks the chunk, the chunk is searched
    /// in memory, and its first gram must equal the fence.
    fn gram(&self, gram: &str) -> Result<Option<GramEntry>> {
        let key = gram.as_bytes();
        let (grams, ..) = self.gram_layout();
        if key.len() > MAX_GRAM_BYTES || grams == 0 {
            return Ok(None);
        }
        let fences = self.fences()?;
        let chunk = fences.partition_point(|f| f.as_ref() <= key);
        if chunk == 0 {
            return Ok(None);
        }
        let mut found = None;
        self.gram_chunk(chunk - 1, &mut Vec::new(), |current, entry| {
            if current == key {
                found = Some(entry()?);
            }
            Ok(current < key)
        })?;
        Ok(found)
    }

    /// Passes the grams of one directory chunk to `each`, in order and with
    /// a way to their checked entries, until it returns false.
    fn gram_chunk(
        &self,
        chunk: usize,
        entries: &mut Vec<u8>,
        mut each: impl FnMut(&[u8], &dyn Fn() -> Result<GramEntry>) -> Result<bool>,
    ) -> Result<()> {
        let fences = self.fences()?;
        let (grams, postings, directory) = self.gram_layout();
        let start = chunk as u64 * CHUNK;
        let count = CHUNK.min(grams - start);
        entries.clear();
        entries.resize((count * GRAM_ENTRY) as usize, 0);
        self.gram_read(directory + start * GRAM_ENTRY, entries)?;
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
            if (n == 0 && current != fences[chunk].as_ref())
                || previous.is_some_and(|p| p >= current)
            {
                return Err(Error::Corrupt("word dictionary gram order".into()));
            }
            previous = Some(current);
            let checked = || {
                let found = GramEntry {
                    offset: u64_at(entry, 16),
                    len: u32_at(entry, 24),
                    count: u32_at(entry, 28),
                };
                let span = directory - postings;
                if found.count == 0
                    || u64::from(found.count) > self.header.tokens
                    || found
                        .offset
                        .checked_add(u64::from(found.len))
                        .is_none_or(|e| e > span)
                {
                    return Err(Error::Corrupt("word dictionary gram bounds".into()));
                }
                Ok(found)
            };
            if !each(current, &checked)? {
                break;
            }
        }
        Ok(())
    }

    /// Ids of the words that contain `term`; `None` when more than `most`
    /// do. For terms the gram lists do not answer by themselves.
    fn containing(&self, term: &str, most: u32) -> Result<Option<Vec<u32>>> {
        if self.has_grams() && term.chars().count() == 2 {
            self.containing_pair(term, most)
        } else {
            self.scan_containing(term, most)
        }
    }

    /// `scan_containing` for two characters, from the gram lists. A longer
    /// word with the pair has another character behind it or in front of it:
    /// the lists of the grams that start or end with the pair name these
    /// words and no others. The word that is the pair has no gram.
    fn containing_pair(&self, pair: &str, most: u32) -> Result<Option<Vec<u32>>> {
        let key = pair.as_bytes();
        let fences = self.fences()?;
        let mut entries: Vec<GramEntry> = Vec::new();
        let mut bytes = Vec::new();
        for (n, first) in fences.iter().enumerate() {
            let next = fences.get(n + 1).map(Box::as_ref);
            let starts = (first.as_ref() <= key || first.starts_with(key))
                && next.is_none_or(|next| next > key);
            if !starts && !may_end_with(first, next, key) {
                continue;
            }
            self.gram_chunk(n, &mut bytes, |gram, entry| {
                // Three characters: with the pair at its start and at its end
                // it is listed once.
                if gram.starts_with(key) || gram.ends_with(key) {
                    entries.push(entry()?);
                }
                Ok(true)
            })?;
        }
        let mut tokens = Vec::new();
        for entry in entries {
            if entry.count > most {
                return Ok(None);
            }
            self.gram_bytes(entry, &mut bytes)?;
            let mut at = 0;
            read_sorted(
                &bytes,
                &mut at,
                u64::from(entry.count),
                self.header.tokens,
                &mut tokens,
            )?;
            if at != bytes.len() {
                return Err(Error::Corrupt("word dictionary gram posting length".into()));
            }
        }
        tokens.extend(self.exact_word_in(pair, &mut Decoded::default())?);
        sort_slots(&mut tokens, self.header.tokens as usize);
        Ok((tokens.len() as u64 <= u64::from(most)).then_some(tokens))
    }

    /// Candidate words for `term` under `mode`; `None` leaves the term on
    /// the trigram path. Only terms made of letters and digits are answered.
    ///
    /// Word: the word equal to the term. Prefix: the sorted range of words
    /// that start with it. Substring: the words that contain it, from the
    /// trigram index over words (three characters or more).
    pub(crate) fn plan_for(&self, term: &str, mode: crate::Match) -> Result<Option<Plan>> {
        if term.is_empty() || !term.chars().all(char::is_alphanumeric) {
            return Ok(None);
        }
        if !self.has_grams() && mode == crate::Match::Substring {
            // No gram lists: the words that contain the term, by a scan of
            // the word texts. A term of letters and digits occurs in a text
            // exactly when it occurs inside one of its words.
            return Ok(self
                .scan_containing(term, MAX_TERM_TOKENS)?
                .map(|tokens| Plan {
                    tokens,
                    ..Plan::default()
                }));
        }
        if self.has_grams() && (mode == crate::Match::Substring || term.chars().nth(1).is_none()) {
            return Ok(self.plan(term, MAX_TERM_TOKENS)?.map(|tokens| Plan {
                tokens,
                ..Plan::default()
            }));
        }
        // The search leaves the block of its last bound decoded; the slot
        // spans come from it when they can.
        let mut decoded = Decoded::default();
        let range = if mode == crate::Match::Word {
            self.exact_word_in(term, &mut decoded)?
        } else {
            self.prefix_range_in(term, &mut decoded)?
        };
        let (range_bytes, exact) = if range.is_empty() {
            (0, None)
        } else {
            let end = self.posting_bounds(range.end - 1, &mut decoded)?;
            let start = self.posting_bounds(range.start, &mut decoded)?;
            let exact = (mode == crate::Match::Word && range.len() == 1).then_some(start);
            (end.1 - start.0, exact)
        };
        Ok(Some(Plan {
            tokens: Vec::new(),
            range,
            range_bytes,
            exact,
            boundary: true,
        }))
    }

    /// Ids of the words that contain `term`; `None` when more than
    /// `most` do (the term is then verified on the documents).
    ///
    /// Words are rebuilt in one buffer straight from the loaded blocks. A
    /// word shares its first `shared` bytes with the previous one, so an
    /// occurrence there carries over and only those that end in its own bytes
    /// are looked for. Candidates are checked again on decoded blocks.
    #[inline(never)]
    fn scan_containing(&self, term: &str, most: u32) -> Result<Option<Vec<u32>>> {
        const ONES: u64 = 0x0101_0101_0101_0101;
        let needle = term.as_bytes();
        let n = needle.len();
        let Some(&last) = needle.last() else {
            return Ok(None);
        };
        let corrupt = || Error::Corrupt("word dictionary word block".into());
        let mut tokens = Vec::new();
        let mut loaded = Decoded::default();
        // The word so far is `word[..len]`; what follows is left over.
        let mut word = vec![0u8; 64];
        let mut id = 0u32;
        let blocks = self.block_count();
        let mut block = 0;
        while block < blocks {
            let count = RECORDS_BLOCKS.min(blocks - block);
            self.load_blocks(block..block + count, None, &mut loaded)?;
            let base = loaded.text_at(0);
            for b in 0..count {
                let raw = &loaded.raw
                    [(loaded.text_at(b) - base) as usize..(loaded.text_at(b + 1) - base) as usize];
                let words = (self.header.tokens
                    - u64::from(block + b) * u64::from(WORDS_PER_BLOCK))
                .min(u64::from(WORDS_PER_BLOCK));
                let mut at = 0;
                // End of the first occurrence in the word; none: `usize::MAX`.
                let mut found = usize::MAX;
                let mut len = 0;
                for k in 0..words {
                    let shared = usize::try_from(short_varint(raw, &mut at)?).unwrap_or(usize::MAX);
                    let suffix = usize::try_from(short_varint(raw, &mut at)?).unwrap_or(usize::MAX);
                    if (k == 0 && shared != 0) || shared > len || suffix == 0 {
                        return Err(corrupt());
                    }
                    // Most words end in a few new bytes without the last one
                    // of the needle: eight are taken and looked at together.
                    if suffix <= 8
                        && shared + 8 <= word.len()
                        && let Some(eight) = raw.get(at..).and_then(|b| b.first_chunk::<8>())
                    {
                        word[shared..shared + 8].copy_from_slice(eight);
                        let other = u64::from_le_bytes(*eight) ^ (ONES * u64::from(last));
                        let equal = other.wrapping_sub(ONES) & !other & (ONES << 7);
                        if equal << (64 - 8 * suffix) == 0 {
                            at += suffix;
                            short_varint(raw, &mut at)?;
                            len = shared + suffix;
                            if found > shared {
                                found = usize::MAX;
                            } else {
                                if tokens.len() as u32 == most {
                                    return Ok(None);
                                }
                                tokens.push(id);
                            }
                            id += 1;
                            continue;
                        }
                    }
                    let bytes = at
                        .checked_add(suffix)
                        .and_then(|e| raw.get(at..e))
                        .ok_or_else(corrupt)?;
                    at += suffix;
                    short_varint(raw, &mut at)?;
                    len = shared + suffix;
                    if word.len() < len {
                        word.resize(len * 2, 0);
                    }
                    if found > shared {
                        found = usize::MAX;
                    }
                    // A few bytes each: a loop costs less than a copy and a
                    // search called for every word of the dictionary.
                    for (end, &byte) in (shared + 1..).zip(bytes) {
                        word[end - 1] = byte;
                        if byte == last
                            && end >= n
                            && found == usize::MAX
                            && word[end - n..end] == *needle
                        {
                            found = end;
                        }
                    }
                    if found != usize::MAX {
                        if tokens.len() as u32 == most {
                            return Ok(None);
                        }
                        tokens.push(id);
                    }
                    id += 1;
                }
                if at != raw.len() {
                    return Err(corrupt());
                }
            }
            block += count;
        }
        Ok(Some(tokens))
    }

    /// The word equal to `term`, as a range of zero or one word.
    #[cfg(test)]
    fn exact_word(&self, term: &str) -> Result<std::ops::Range<u32>> {
        self.exact_word_in(term, &mut Decoded::default())
    }

    /// `exact_word`; `decoded` keeps the block of the word.
    fn exact_word_in(&self, term: &str, decoded: &mut Decoded) -> Result<std::ops::Range<u32>> {
        let t = term.as_bytes();
        let tokens = self.header.tokens as u32;
        let start = self.token_bound(0, tokens, decoded, &|s| s < t)?;
        if start == tokens {
            return Ok(start..start);
        }
        let block = start / WORDS_PER_BLOCK;
        if start < decoded.first || start >= decoded.end() {
            self.decode(block..block + 1, None, decoded)?;
        }
        Ok(if decoded.word(start - decoded.first) == t {
            start..start + 1
        } else {
            start..start
        })
    }

    fn block_count(&self) -> u32 {
        self.header.tokens.div_ceil(u64::from(WORDS_PER_BLOCK)) as u32
    }

    /// Decode `blocks` into `out` with one table read and one text read:
    /// as many as fit in `limit` text bytes. Returns how many were decoded;
    /// 0 when the first block alone is larger. Every word is checked to
    /// follow the previous one, and every block's slot-list lengths to add
    /// up to the table.
    fn decode(
        &self,
        blocks: std::ops::Range<u32>,
        limit: Option<u64>,
        out: &mut Decoded,
    ) -> Result<u32> {
        let n = self.load_blocks(blocks, limit, out)?;
        if n > 0 {
            self.decode_loaded(out, 0..n)?;
        }
        Ok(n)
    }

    /// Read the table entries and text of `blocks` into `out` without
    /// decoding them: as many as fit in `limit` text bytes (0 when the first
    /// block alone is larger). Clears the decoded words.
    fn load_blocks(
        &self,
        blocks: std::ops::Range<u32>,
        limit: Option<u64>,
        out: &mut Decoded,
    ) -> Result<u32> {
        if blocks.start >= blocks.end || blocks.end > self.block_count() {
            return Err(Error::Corrupt("word dictionary block range".into()));
        }
        let n = blocks.end - blocks.start;
        out.table.resize((n as usize + 1) * BLOCK_ENTRY as usize, 0);
        self.read(
            self.header.off_blocks + u64::from(blocks.start) * BLOCK_ENTRY,
            &mut out.table,
        )?;
        let text_span = self.header.off_blocks - self.header.off_text;
        let post_span = self.header.off_text - HEADER;
        let text_at = out.text_at(0);
        let mut fit = 0;
        while fit < n {
            let (t1, p1) = (out.text_at(fit + 1), out.post_at(fit + 1));
            if out.text_at(fit) >= t1 || t1 > text_span || out.post_at(fit) >= p1 || p1 > post_span
            {
                return Err(Error::Corrupt("word dictionary block table".into()));
            }
            if limit.is_some_and(|l| t1 - text_at > l) {
                break;
            }
            fit += 1;
        }
        out.block = blocks.start;
        out.first = blocks.start * WORDS_PER_BLOCK;
        out.text.clear();
        out.ends.clear();
        out.postings.clear();
        if fit > 0 {
            out.raw.resize((out.text_at(fit) - text_at) as usize, 0);
            self.read(self.header.off_text + text_at, &mut out.raw)?;
        }
        Ok(fit)
    }

    /// Decode the loaded blocks `range` (relative to the loaded ones).
    fn decode_loaded(&self, out: &mut Decoded, range: std::ops::Range<u32>) -> Result<()> {
        self.decode_loaded_upto(out, range, WORDS_PER_BLOCK)
    }

    /// Decode the loaded blocks `range`, stopping after the first `upto`
    /// words of the last one. The block-end checks run only on blocks
    /// decoded to their end.
    fn decode_loaded_upto(
        &self,
        out: &mut Decoded,
        range: std::ops::Range<u32>,
        upto: u32,
    ) -> Result<()> {
        let post_span = self.header.off_text - HEADER;
        let base = out.text_at(0);
        let corrupt = || Error::Corrupt("word dictionary word block".into());
        out.first = (out.block + range.start) * WORDS_PER_BLOCK;
        out.text.clear();
        out.ends.clear();
        out.postings.clear();
        let mut previous = 0..0;
        let mut last_posting = 0;
        for b in range.clone() {
            let block = u64::from(out.block + b);
            let in_block = (self.header.tokens - block * u64::from(WORDS_PER_BLOCK))
                .min(u64::from(WORDS_PER_BLOCK));
            let words = if b + 1 == range.end {
                in_block.min(u64::from(upto))
            } else {
                in_block
            };
            let (from, to) = (
                (out.text_at(b) - base) as usize,
                (out.text_at(b + 1) - base) as usize,
            );
            let mut posting = out.post_at(b);
            let end_posting = out.post_at(b + 1);
            let Decoded {
                raw,
                text,
                ends,
                postings,
                ..
            } = out;
            let raw = &raw[from..to];
            text.reserve(raw.len() * 2);
            ends.reserve(words as usize);
            postings.reserve(words as usize + 1);
            let mut at = 0;
            for k in 0..words {
                let shared = usize::try_from(short_varint(raw, &mut at)?).unwrap_or(usize::MAX);
                let suffix = usize::try_from(short_varint(raw, &mut at)?).unwrap_or(usize::MAX);
                if (k == 0 && shared != 0) || shared > previous.len() || suffix == 0 {
                    return Err(corrupt());
                }
                let bytes = at
                    .checked_add(suffix)
                    .and_then(|e| raw.get(at..e))
                    .ok_or_else(corrupt)?;
                at += suffix;
                let start = text.len();
                text.extend_from_within(previous.start..previous.start + shared);
                text.extend_from_slice(bytes);
                if !previous.is_empty() && text[previous.clone()] >= text[start..] {
                    return Err(Error::Corrupt("word dictionary word order".into()));
                }
                let len = short_varint(raw, &mut at)?;
                postings.push(posting);
                posting = posting
                    .checked_add(len)
                    .filter(|&p| len > 0 && p <= post_span)
                    .ok_or_else(corrupt)?;
                ends.push(
                    u32::try_from(text.len())
                        .map_err(|_| Error::Corrupt("word dictionary block size".into()))?,
                );
                previous = start..text.len();
            }
            if words == in_block && (at != raw.len() || posting != end_posting) {
                return Err(corrupt());
            }
            last_posting = posting;
        }
        out.postings.push(last_posting);
        Ok(())
    }

    /// `decode` of the slot-list places alone, not the words.
    fn decode_postings(&self, blocks: std::ops::Range<u32>, out: &mut Decoded) -> Result<()> {
        let count = self.load_blocks(blocks, None, out)?;
        let corrupt = || Error::Corrupt("word dictionary word block".into());
        let base = out.text_at(0);
        for b in 0..count {
            let block = u64::from(out.block + b);
            let words = (self.header.tokens - block * u64::from(WORDS_PER_BLOCK))
                .min(u64::from(WORDS_PER_BLOCK));
            let raw = (out.text_at(b) - base) as usize..(out.text_at(b + 1) - base) as usize;
            let (mut posting, end) = (out.post_at(b), out.post_at(b + 1));
            let raw = &out.raw[raw];
            let mut at = 0;
            for _ in 0..words {
                varint(raw, &mut at)?;
                let suffix = usize::try_from(varint(raw, &mut at)?).unwrap_or(usize::MAX);
                at = (at.checked_add(suffix).filter(|&at| at < raw.len())).ok_or_else(corrupt)?;
                let len = varint(raw, &mut at)?;
                out.postings.push(posting);
                posting = (posting.checked_add(len))
                    .filter(|&p| len > 0 && p <= end)
                    .ok_or_else(corrupt)?;
            }
            if at != raw.len() || posting != end {
                return Err(corrupt());
            }
        }
        out.postings.push(out.post_at(count));
        Ok(())
    }

    /// First word of loaded block `b`, read from the loaded text.
    fn loaded_first_word<'a>(&self, out: &'a Decoded, b: u32) -> Result<&'a [u8]> {
        let base = out.text_at(0);
        let raw = &out.raw[(out.text_at(b) - base) as usize..(out.text_at(b + 1) - base) as usize];
        let mut at = 0;
        let shared = varint(raw, &mut at)?;
        let len = usize::try_from(varint(raw, &mut at)?).unwrap_or(usize::MAX);
        if shared != 0 || len == 0 {
            return Err(Error::Corrupt("word dictionary word block".into()));
        }
        at.checked_add(len)
            .and_then(|e| raw.get(at..e))
            .ok_or_else(|| Error::Corrupt("word dictionary word block".into()))
    }

    /// One window of `lo..hi` for `token_bound`: the blocks are read at
    /// once, searched by their first words, and only the block holding the
    /// bound is decoded.
    fn window_bound(
        &self,
        lo: u32,
        hi: u32,
        limit: Option<u64>,
        out: &mut Decoded,
        before: &dyn Fn(&[u8]) -> bool,
    ) -> Result<Window> {
        let blocks = lo / WORDS_PER_BLOCK..(hi - 1) / WORDS_PER_BLOCK + 1;
        let wanted = blocks.end - blocks.start;
        let n = self.load_blocks(blocks, limit, out)?;
        if n == 0 {
            return Ok(Window::Empty);
        }
        // The last loaded block whose first word is before (or the first).
        let (mut a, mut b) = (1, n);
        while a < b {
            let mid = a + (b - a) / 2;
            if before(self.loaded_first_word(out, mid)?) {
                a = mid + 1;
            } else {
                b = mid;
            }
        }
        let k = a - 1;
        self.decode_loaded(out, k..k + 1)?;
        let end = out.end().min(hi);
        let (mut x, mut y) = (lo.max(out.first) - out.first, end - out.first);
        if before(out.word(y - 1)) {
            // The next block starts with a word not before, or `hi` is near.
            return Ok(if k + 1 < n || n == wanted {
                Window::Found(end)
            } else {
                Window::Continue(end)
            });
        }
        while x < y {
            let mid = x + (y - x) / 2;
            if before(out.word(mid)) {
                x = mid + 1;
            } else {
                y = mid;
            }
        }
        Ok(Window::Found(out.first + x))
    }

    /// First word of `block`: one table read and one short text read.
    fn first_word(&self, block: u32, out: &mut Vec<u8>) -> Result<()> {
        if block >= self.block_count() {
            return Err(Error::Corrupt("word dictionary block range".into()));
        }
        let mut entry = [0u8; 2 * BLOCK_ENTRY as usize];
        self.read(
            self.header.off_blocks + u64::from(block) * BLOCK_ENTRY,
            &mut entry,
        )?;
        let (start, end) = (
            u64::from(u32_at(&entry, 0)),
            u64::from(u32_at(&entry, BLOCK_ENTRY as usize)),
        );
        if start >= end || end > self.header.off_blocks - self.header.off_text {
            return Err(Error::Corrupt("word dictionary block table".into()));
        }
        out.resize((end - start).min(32) as usize, 0);
        self.read(self.header.off_text + start, out)?;
        let mut at = 0;
        let shared = varint(out, &mut at)?;
        let len = usize::try_from(varint(out, &mut at)?).unwrap_or(usize::MAX);
        if shared != 0 || len == 0 || at.saturating_add(len) as u64 > end - start {
            return Err(Error::Corrupt("word dictionary word block".into()));
        }
        if at + len > out.len() {
            out.resize(at + len, 0);
            self.read(self.header.off_text + start, out)?;
        }
        out.truncate(at + len);
        out.drain(..at);
        Ok(())
    }

    #[cfg(test)]
    fn token_text(&self, token: u32, out: &mut Vec<u8>) -> Result<()> {
        let mut decoded = Decoded::default();
        let block = token / WORDS_PER_BLOCK;
        self.decode(block..block + 1, None, &mut decoded)?;
        out.clear();
        out.extend_from_slice(decoded.word(token - decoded.first));
        Ok(())
    }

    /// Slot-list start and end of one word, relative to their section.
    fn posting_bounds(&self, token: u32, decoded: &mut Decoded) -> Result<(u64, u64)> {
        if token < decoded.first || token >= decoded.end() {
            let block = token / WORDS_PER_BLOCK;
            self.decode(block..block + 1, None, decoded)?;
        }
        Ok(decoded.posting(token - decoded.first))
    }

    fn probes(&self) -> &[Probe] {
        self.probes.get_or_init(|| {
            let ends = self.block_count() / WINDOW_BLOCKS + 1;
            let most = 1 << CACHED_PROBE_LEVELS;
            let nodes = ends.next_power_of_two().min(most);
            (0..nodes).map(|_| Default::default()).collect()
        })
    }
    /// Lowest token in `lo..hi` for which `before` is false; `before` must
    /// hold for a prefix of the sorted list. Single probes on block first
    /// words until at most `WINDOW_BLOCKS` blocks remain; then up to
    /// `PROBE_WINDOWS` windows of blocks are decoded in order and searched in
    /// memory, and single probes finish the rest.
    fn token_bound(
        &self,
        mut lo: u32,
        mut hi: u32,
        decoded: &mut Decoded,
        before: &dyn Fn(&[u8]) -> bool,
    ) -> Result<u32> {
        let mut text = Vec::new();
        let whole = lo == 0 && u64::from(hi) == self.header.tokens;
        let probes: &[_] = if whole { self.probes() } else { &[] };
        let mut node = 1;
        let mut windows = PROBE_WINDOWS;
        while lo < hi {
            let (blo, bhi) = (lo / WORDS_PER_BLOCK, (hi - 1) / WORDS_PER_BLOCK + 1);
            if (bhi - blo <= WINDOW_BLOCKS && windows > 0) || bhi - blo == 1 {
                let limit = (windows > 0).then_some(PROBE_WINDOW);
                windows = windows.saturating_sub(1);
                match self.window_bound(lo, hi, limit, decoded, before)? {
                    Window::Empty => windows = 0,
                    Window::Found(bound) => return Ok(bound),
                    Window::Continue(next) => lo = next,
                }
                continue;
            }
            // At least two blocks: the middle one starts after `lo`.
            let mid = blo + (bhi - blo) / 2;
            let slot = probes.get(node);
            let word = match slot.and_then(|s| s.get()) {
                Some(word) => &**word,
                None => {
                    self.first_word(mid, &mut text)?;
                    match slot {
                        Some(slot) => &**slot.get_or_init(|| text.as_slice().into()),
                        None => text.as_slice(),
                    }
                }
            };
            let after = before(word);
            node = 2 * node + usize::from(after);
            if after {
                lo = mid * WORDS_PER_BLOCK + 1;
            } else {
                hi = mid * WORDS_PER_BLOCK;
            }
        }
        Ok(lo)
    }

    /// Tokens that start with `term`: a contiguous range of the sorted list.
    /// The end is first looked for in one window after the start; past it,
    /// galloping probes on block first words bound the end and a search
    /// finds it.
    #[cfg(test)]
    pub(crate) fn prefix_range(&self, term: &str) -> Result<std::ops::Range<u32>> {
        self.prefix_range_in(term, &mut Decoded::default())
    }

    fn prefix_range_in(&self, term: &str, decoded: &mut Decoded) -> Result<std::ops::Range<u32>> {
        let t = term.as_bytes();
        let tokens = self.header.tokens as u32;
        let start = self.token_bound(0, tokens, decoded, &|s| s < t)?;
        if start == tokens {
            return Ok(start..start);
        }
        // Few words start with most terms: the end is often in the block that
        // the start was found in.
        let mut lo = start;
        if start >= decoded.first && start < decoded.end() {
            while lo < decoded.end() {
                if !decoded.word(lo - decoded.first).starts_with(t) {
                    return Ok(start..lo);
                }
                lo += 1;
            }
            if lo == tokens {
                return Ok(start..lo);
            }
        }
        let hi = tokens.min(lo.saturating_add(WINDOW_TOKENS));
        let within = |s: &[u8]| s.starts_with(t);
        match self.window_bound(lo, hi, Some(PROBE_WINDOW), decoded, &within)? {
            Window::Found(end) if end < hi || hi == tokens => return Ok(start..end),
            Window::Found(next) | Window::Continue(next) => lo = next,
            Window::Empty => {}
        }
        // A longer range: gallop to a block past its end, then search.
        let mut step = WINDOW_BLOCKS;
        let mut text = Vec::new();
        let hi = loop {
            let probe = (lo / WORDS_PER_BLOCK).saturating_add(step);
            if probe >= self.block_count() {
                break tokens;
            }
            self.first_word(probe, &mut text)?;
            if !text.starts_with(t) {
                break probe * WORDS_PER_BLOCK;
            }
            lo = probe * WORDS_PER_BLOCK + 1;
            step = step.saturating_mul(2);
        };
        let end = self.token_bound(lo, hi, decoded, &|s| s.starts_with(t))?;
        Ok(start..end)
    }

    #[cfg(test)]
    pub(crate) fn prefix_range_bisect(&self, term: &str) -> Result<std::ops::Range<u32>> {
        let t = term.as_bytes();
        let mut text = Vec::new();
        let mut search =
            |mut lo: u32, mut hi: u32, before: &dyn Fn(&[u8]) -> bool| -> Result<u32> {
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    self.token_text(mid, &mut text)?;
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
    fn plan(&self, term: &str, most: u32) -> Result<Option<Vec<u32>>> {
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
        let mut bytes = Vec::new();
        self.gram_bytes(entries[0], &mut bytes)?;
        let mut at = 0;
        read_sorted(
            &bytes,
            &mut at,
            u64::from(entries[0].count),
            self.header.tokens,
            &mut tokens,
        )?;
        if at != bytes.len() {
            return Err(Error::Corrupt("word dictionary gram posting length".into()));
        }
        for e in &entries[1..] {
            // Few candidates are cheaper to check as strings than another
            // list. More than a first page takes would send a rare term to
            // the documents as if it were a broad one: read on.
            if tokens.len() <= 8
                || (tokens.len() <= FIRST_PAGE_SINGLE_TOKENS as usize
                    && u64::from(e.count) > 64 * tokens.len() as u64)
            {
                break;
            }
            self.gram_bytes(*e, &mut bytes)?;
            retain_sorted(&bytes, u64::from(e.count), self.header.tokens, &mut tokens)?;
        }
        Ok((tokens.len() as u32 <= most).then_some(tokens))
    }

    /// The encoded list of gram `e`, into `bytes`.
    fn gram_bytes(&self, e: GramEntry, bytes: &mut Vec<u8>) -> Result<()> {
        bytes.clear();
        bytes.resize(e.len as usize, 0);
        let (_, postings, _) = self.gram_layout();
        self.gram_read(postings + e.offset, bytes)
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
        Ok(self
            .slots_within(term, plan, cancel, mode, u64::MAX)?
            .unwrap_or_default())
    }
    /// Documents worth reading before `late_plan`: it costs about as much.
    pub(crate) fn late_plan_cost(&self, term: &str) -> u64 {
        if self.has_grams() && term_grams(term).is_some() {
            return 0;
        }
        (self.header.off_blocks - self.header.off_text) / 16384
    }
    /// Candidate words of a substring term whose search already read documents
    /// for little: also for a term with too few characters for the gram lists,
    /// and with more words than a search plans for ahead.
    pub(crate) fn late_plan(&self, term: &str) -> Result<Option<Plan>> {
        if term.is_empty() || !term.chars().all(char::is_alphanumeric) {
            return Ok(None);
        }
        let tokens = if self.has_grams() && term_grams(term).is_some() {
            self.plan(term, LATE_TOKENS)?
        } else {
            self.containing(term, LATE_TOKENS)?
        };
        Ok(tokens.map(|tokens| Plan {
            tokens,
            ..Plan::default()
        }))
    }
    /// The next slots of a list, ascending; none at its end.
    pub(crate) fn read_part(&self, rest: &mut Rest) -> Result<Vec<u32>> {
        let corrupt = || Error::Corrupt("word dictionary slot list".into());
        let limit = self.header.binding.slots;
        let mut slots = Vec::new();
        if rest.count.is_some() && rest.left == 0 {
            return Ok(slots);
        }
        let len = rest.window.min(rest.end - rest.at) as usize;
        rest.window = (rest.window * 4).min(LAST_WINDOW);
        let mut buffer = vec![0; len];
        self.read(HEADER + rest.at, &mut buffer)?;
        let whole = rest.at + len as u64 == rest.end;
        let mut at = 0;
        let count = match rest.count {
            Some(count) => count,
            None => {
                let (count, start) = slot_lists::count(&buffer, rest.end - rest.at)?;
                if count as u64 > limit {
                    return Err(corrupt());
                }
                (rest.count, rest.left, at) = (Some(count), count, start);
                count
            }
        };
        while rest.left > 0
            && slots.len() < PART_SLOTS
            && (whole || buffer.len() - at >= BLOCK_BYTES)
        {
            let from = slots.len();
            slots.resize(from + rest.left.min(super::counts::BLOCK), 0);
            let block = &mut slots[from..];
            at += slot_lists::read_block(&buffer[at..], count, rest.low, block)?;
            let last = block[block.len() - 1];
            if u64::from(last) >= limit {
                return Err(corrupt());
            }
            rest.left -= block.len();
            rest.low = last.saturating_add(1);
        }
        rest.at += at as u64;
        if rest.left == 0 && rest.at != rest.end {
            return Err(corrupt());
        }
        Ok(slots)
    }
    /// `term_slots`, or `None` once the lists of scattered words take more
    /// than `most` bytes.
    pub(crate) fn slots_within(
        &self,
        term: &str,
        plan: &Plan,
        cancel: Option<&crate::CancelToken>,
        mode: crate::Match,
        most: u64,
    ) -> Result<Option<Vec<u32>>> {
        let mut slots = Vec::new();
        let mut decoded = Decoded::default();
        let mut picks = Vec::new();
        let mut buffer = Vec::new();
        if !self.scattered_slots(
            &plan.tokens,
            term,
            mode,
            cancel,
            most,
            &mut decoded,
            &mut picks,
            &mut buffer,
            &mut slots,
        )? {
            return Ok(None);
        }
        if let Some(span) = plan.exact {
            self.read_slots(&[span], cancel, &mut buffer, &mut slots)?;
            return Ok(Some(slots));
        }
        let mut first = plan.range.start;
        while first < plan.range.end {
            crate::cancel::check(cancel)?;
            let last = plan.range.end.min(first + RANGE_TOKENS);
            self.decode(
                first / WORDS_PER_BLOCK..(last - 1) / WORDS_PER_BLOCK + 1,
                None,
                &mut decoded,
            )?;
            picks.clear();
            for id in first..last {
                let k = id - decoded.first;
                let word = decoded.word(k);
                if !word.starts_with(term.as_bytes()) {
                    return Err(Error::Corrupt("word dictionary token order".into()));
                }
                if word_matches(word, term, mode)? {
                    picks.push(decoded.posting(k));
                }
            }
            self.read_slots(&picks, cancel, &mut buffer, &mut slots)?;
            first = last;
        }
        sort_slots(&mut slots, self.header.binding.slots as usize);
        Ok(Some(slots))
    }

    /// Slots of sorted, scattered `tokens` outside a prefix range. Nearby
    /// tokens share one read of their blocks; only blocks holding a token are
    /// decoded, and only the slot lists of matching words are read. False:
    /// they take more than `most` bytes, and the rest was not read.
    #[allow(clippy::too_many_arguments)]
    fn scattered_slots(
        &self,
        tokens: &[u32],
        term: &str,
        mode: crate::Match,
        cancel: Option<&crate::CancelToken>,
        most: u64,
        decoded: &mut Decoded,
        picks: &mut Vec<(u64, u64)>,
        buffer: &mut Vec<u8>,
        slots: &mut Vec<u32>,
    ) -> Result<bool> {
        let mut bytes = 0;
        let mut i = 0;
        while i < tokens.len() {
            crate::cancel::check(cancel)?;
            let first = tokens[i];
            let mut j = i + 1;
            while j < tokens.len()
                && tokens[j] - first < RANGE_TOKENS
                && tokens[j] - tokens[j - 1] <= SCATTER_ID_GAP
            {
                j += 1;
            }
            let last = tokens[j - 1];
            if u64::from(last) >= self.header.tokens {
                return Err(Error::Corrupt("word dictionary token id".into()));
            }
            let span = first / WORDS_PER_BLOCK;
            self.load_blocks(span..last / WORDS_PER_BLOCK + 1, None, decoded)?;
            picks.clear();
            let mut k = i;
            while k < j {
                let block = tokens[k] / WORDS_PER_BLOCK - span;
                // Words after the block's last candidate are not needed.
                let mut end = k;
                while end + 1 < j && tokens[end + 1] / WORDS_PER_BLOCK - span == block {
                    end += 1;
                }
                self.decode_loaded_upto(
                    decoded,
                    block..block + 1,
                    tokens[end] % WORDS_PER_BLOCK + 1,
                )?;
                while k < j && tokens[k] / WORDS_PER_BLOCK - span == block {
                    let at = tokens[k] - decoded.first;
                    if word_matches(decoded.word(at), term, mode)? {
                        picks.push(decoded.posting(at));
                    }
                    k += 1;
                }
            }
            bytes += picks.iter().map(|(start, end)| end - start).sum::<u64>();
            if bytes > most {
                return Ok(false);
            }
            self.read_slots(picks, cancel, buffer, slots)?;
            i = j;
        }
        Ok(true)
    }

    /// Slot lists at the ascending spans `picks`. Nearby lists share one
    /// read: a positional read costs far more than the few unused bytes
    /// between them.
    fn read_slots(
        &self,
        picks: &[(u64, u64)],
        cancel: Option<&crate::CancelToken>,
        buffer: &mut Vec<u8>,
        slots: &mut Vec<u32>,
    ) -> Result<()> {
        let mut i = 0;
        while i < picks.len() {
            let base = picks[i].0;
            let mut j = i + 1;
            while j < picks.len()
                && picks[j].1 - base <= RANGE_WINDOW
                && picks[j].0 - picks[j - 1].1 <= SCATTER_BYTE_GAP
            {
                j += 1;
            }
            crate::cancel::check(cancel)?;
            buffer.resize((picks[j - 1].1 - base) as usize, 0);
            self.read(HEADER + base, buffer)?;
            for &(start, end) in &picks[i..j] {
                slot_lists::read(
                    &buffer[(start - base) as usize..(end - base) as usize],
                    self.header.binding.slots,
                    slots,
                )?;
            }
            i = j;
        }
        Ok(())
    }
}

/// Whether a dictionary word matches `term` under `mode`. A word is a
/// whitespace-free run of the folded text, so word boundaries inside it are
/// exact for every mode.
fn word_matches(word: &[u8], term: &str, mode: crate::Match) -> Result<bool> {
    let Ok(token) = std::str::from_utf8(word) else {
        return Err(Error::Corrupt("word dictionary token UTF-8".into()));
    };
    Ok(token.contains(term) && crate::index::term_in(token, term, mode))
}

/// Front-coded word blocks and their table, written as words arrive in
/// order. Each word records the byte length of its slot list.
#[derive(Default)]
pub(super) struct BlockEncoder {
    previous: Vec<u8>,
    words: u64,
    text_len: u64,
    slots_len: u64,
    buffer: Vec<u8>,
}
impl BlockEncoder {
    pub(super) fn push(
        &mut self,
        word: &[u8],
        slots_len: u64,
        text: &mut impl Write,
        table: &mut impl Write,
    ) -> Result<()> {
        let shared = if self.words.is_multiple_of(u64::from(WORDS_PER_BLOCK)) {
            table.write_all(&self.entry()?)?;
            0
        } else {
            self.previous
                .iter()
                .zip(word)
                .take_while(|(a, b)| a == b)
                .count()
        };
        self.buffer.clear();
        put_varint(&mut self.buffer, shared as u64);
        put_varint(&mut self.buffer, (word.len() - shared) as u64);
        self.buffer.extend_from_slice(&word[shared..]);
        put_varint(&mut self.buffer, slots_len);
        text.write_all(&self.buffer)?;
        self.text_len += self.buffer.len() as u64;
        self.slots_len += slots_len;
        self.words += 1;
        self.previous.clear();
        self.previous.extend_from_slice(word);
        Ok(())
    }
    fn entry(&self) -> Result<[u8; BLOCK_ENTRY as usize]> {
        let size =
            |v: u64| u32::try_from(v).map_err(|_| Error::Invalid("word dictionary size".into()));
        let mut entry = [0u8; BLOCK_ENTRY as usize];
        entry[..4].copy_from_slice(&size(self.text_len)?.to_le_bytes());
        entry[4..].copy_from_slice(&size(self.slots_len)?.to_le_bytes());
        Ok(entry)
    }
    /// The table's closing entry; returns the text bytes written.
    pub(super) fn finish(&mut self, table: &mut impl Write) -> Result<u64> {
        table.write_all(&self.entry()?)?;
        Ok(self.text_len)
    }
}

/// Build from the run's own checked documents and publish atomically,
/// with bounded memory.
/// Which blocks of a file matched their checksum. Two readers may both check
/// one; the flags guard no other memory.
type Checked = Box<[AtomicBool]>;
fn unchecked(blocks: u64) -> Checked {
    (0..blocks).map(|_| AtomicBool::new(false)).collect()
}
#[cold]
fn check_block(
    file: &RunFile,
    view: &super::mapped::LazyView,
    want: u32,
    n: usize,
    data_end: u64,
) -> Result<()> {
    let start = HEADER + n as u64 * BLOCK;
    let mut bytes = vec![0; (data_end - start).min(BLOCK) as usize];
    view.read(file, start, &mut bytes)?;
    if crc(&bytes) != want {
        return Err(Error::Corrupt(
            "word dictionary block checksum mismatch".into(),
        ));
    }
    Ok(())
}
/// Positional read of a block-checked file (`HEADER`, 64 KiB blocks, a CRC
/// table); every touched block is checked once per handle.
fn checked_read(
    file: &RunFile,
    view: &super::mapped::LazyView,
    crcs: &[u32],
    checked: &Checked,
    data_end: u64,
    offset: u64,
    buffer: &mut [u8],
) -> Result<()> {
    let end = offset
        .checked_add(buffer.len() as u64)
        .filter(|end| offset >= HEADER && *end <= data_end)
        .ok_or_else(|| Error::Corrupt("word dictionary read bounds".into()))?;
    if buffer.is_empty() {
        return Ok(());
    }
    let first = (offset - HEADER) / BLOCK;
    let last = (end - 1 - HEADER) / BLOCK;
    for n in first as usize..=last as usize {
        if !checked[n].load(Ordering::Relaxed) {
            check_block(file, view, crcs[n], n, data_end)?;
            checked[n].store(true, Ordering::Relaxed);
        }
    }
    view.read(file, offset, buffer)
}

/// Gram lists over one dictionary's words (SWGRM001), bound to that
/// dictionary's run binding, word count and block table. A disposable
/// cache: a missing, stale or unreadable header leaves substring terms on
/// the word scan.
pub(crate) struct GramFile {
    file: RunFile,
    view: super::mapped::LazyView,
    crcs: Vec<u32>,
    checked: Checked,
    grams: u64,
    off_postings: u64,
    off_directory: u64,
    data_end: u64,
    fences: std::sync::OnceLock<Vec<Box<[u8]>>>,
    pub(crate) bytes: u64,
}

impl GramFile {
    /// The file at `path`, which did not load, is damaged (`damaged_cache`).
    pub(crate) fn damaged_file(path: &Path, words: &WordIndex) -> bool {
        let binding = words.header.binding;
        super::damaged_cache(path, GRAMS_MAGIC, GRAMS_VERSION, HEADER as usize, binding)
    }
    pub(crate) fn load(path: &Path, words: &WordIndex) -> Result<Self> {
        // No handle with write access outlives the build of a gram file.
        let (file, _) = super::open_read_only(path)?;
        let size = file.metadata()?.len();
        if size < HEADER + 4 {
            return Err(Error::Corrupt("gram file length".into()));
        }
        let mut h = [0u8; HEADER as usize];
        read_at(&file, 0, &mut h)?;
        let b = words.header.binding;
        if &h[..8] != GRAMS_MAGIC
            || u32_at(&h, 8) != GRAMS_VERSION
            || u64::from(u32_at(&h, 12)) != BLOCK
            || crc(&h[..124]) != u32_at(&h, 124)
        {
            return Err(Error::Corrupt("gram file header/version".into()));
        }
        if u64_at(&h, 16) != b.run
            || u64_at(&h, 24) != b.end
            || u32_at(&h, 32) != b.checksum
            || u64_at(&h, 40) != b.sequence
            || u64_at(&h, 48) != b.slots
            || u64_at(&h, 56) != words.header.tokens
            || u32_at(&h, 64) != words.header.table_crc
        {
            return Err(Error::Corrupt("gram file binding".into()));
        }
        let grams = u64_at(&h, 72);
        let (off_postings, off_directory, data_end) =
            (u64_at(&h, 80), u64_at(&h, 88), u64_at(&h, 96));
        let ordered = off_postings == HEADER
            && off_postings <= off_directory
            && off_directory.checked_add(grams * GRAM_ENTRY + grams.div_ceil(CHUNK) * FENCE_ENTRY)
                == Some(data_end);
        let blocks = (data_end - HEADER).div_ceil(BLOCK);
        if !ordered || size != data_end + blocks * 4 {
            return Err(Error::Corrupt("gram file section bounds".into()));
        }
        let mut table = vec![0u8; (blocks * 4) as usize];
        read_at(&file, data_end, &mut table)?;
        if crc(&table) != u32_at(&h, 112) {
            return Err(Error::Corrupt("gram file block table checksum".into()));
        }
        let crcs = table
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect();
        Ok(Self {
            file: RunFile::new(path, file)?,
            view: Default::default(),
            crcs,
            checked: unchecked(blocks),
            grams,
            off_postings,
            off_directory,
            data_end,
            fences: std::sync::OnceLock::new(),
            bytes: size,
        })
    }
    fn read(&self, offset: u64, buffer: &mut [u8]) -> Result<()> {
        checked_read(
            &self.file,
            &self.view,
            &self.crcs,
            &self.checked,
            self.data_end,
            offset,
            buffer,
        )
    }
}

impl WordIndex {
    pub(crate) fn denies_writers(&self) -> bool {
        self.denies_writers
    }
    /// Another handle of this dictionary's file.
    pub(crate) fn guard(&self) -> Result<File> {
        self.file.try_clone()
    }
    /// Data blocks of this file and of the attached gram file.
    pub(crate) fn scrub_blocks(&self) -> (u64, u64) {
        (
            self.crcs.len() as u64,
            self.gram_file.as_ref().map_or(0, |g| g.crcs.len() as u64),
        )
    }
    /// Check data block `n` of this file, or of the attached gram file, as
    /// a read would; a checked block is not checked again by this handle.
    pub(crate) fn check_block(&self, gram: bool, n: u64) -> Result<()> {
        let mut one = [0u8; 1];
        let offset = HEADER + n * BLOCK;
        match (gram, &self.gram_file) {
            (false, _) => self.read(offset, &mut one),
            (true, Some(g)) => g.read(offset, &mut one),
            (true, None) => Ok(()),
        }
    }
    /// Gram lists are available, in this file or an attached gram file.
    pub(crate) fn has_grams(&self) -> bool {
        self.header.grams_built || self.gram_file.is_some()
    }
    /// Attach a gram file; must run before the index is shared.
    pub(crate) fn attach_grams(&mut self, grams: GramFile) {
        self.bytes += grams.bytes;
        self.gram_file = Some(grams);
    }
    pub(crate) fn binding(&self) -> Binding {
        self.header.binding
    }
    pub(crate) fn tokens(&self) -> u64 {
        self.header.tokens
    }
    pub(crate) fn table_crc(&self) -> u32 {
        self.header.table_crc
    }
    /// Run slots the dictionary was built for.
    pub(crate) fn slots(&self) -> u64 {
        self.header.binding.slots
    }
    /// Every word in word order, each block checked once.
    pub(crate) fn records(&self) -> Records<'_> {
        Records {
            index: self,
            next: 0,
            decoded: Decoded::default(),
            window: Vec::new(),
            window_start: 0,
            slots: Vec::new(),
            count_window: Vec::new(),
            count_start: 0,
            count_at: 0,
            codes: Vec::new(),
        }
    }
}

/// Sequential reader over a dictionary's words and, on request, their slot
/// lists. Words alone never read the slot-list section.
pub(crate) struct Records<'a> {
    index: &'a WordIndex,
    next: u32,
    /// Blocks around `next`.
    decoded: Decoded,
    /// Slot-list bytes from `window_start` (relative to their section).
    window: Vec<u8>,
    window_start: u64,
    slots: Vec<u32>,
    /// Count records from `count_start`, and where the next one is; both
    /// relative to their section.
    count_window: Vec<u8>,
    count_start: u64,
    count_at: u64,
    codes: Vec<u8>,
}

/// A word, its slots and the count code of each.
pub(crate) type Counted<'a> = (&'a [u8], &'a [u32], &'a [u8]);

/// Blocks decoded and slot-list bytes read per refill.
const RECORDS_BLOCKS: u32 = 4096 / WORDS_PER_BLOCK;
const RECORDS_WINDOW: u64 = 256 * 1024;

impl Records<'_> {
    /// Index of the next word in `decoded`, or `None` after the last.
    fn advance(&mut self) -> Result<Option<u32>> {
        if u64::from(self.next) >= self.index.header.tokens {
            return Ok(None);
        }
        if self.next >= self.decoded.end() || self.decoded.ends.is_empty() {
            let block = self.next / WORDS_PER_BLOCK;
            let count = RECORDS_BLOCKS.min(self.index.block_count() - block);
            self.index
                .decode(block..block + count, None, &mut self.decoded)?;
        }
        let k = self.next - self.decoded.first;
        self.next += 1;
        Ok(Some(k))
    }

    /// The next word, its slots not read.
    pub(crate) fn next_word(&mut self) -> Result<Option<&[u8]>> {
        Ok(self.advance()?.map(|k| self.decoded.word(k)))
    }

    /// Next word with its sorted slots, or `None` after the last word.
    pub(crate) fn next(&mut self) -> Result<Option<(&[u8], &[u32])>> {
        let Some(k) = self.advance()? else {
            return Ok(None);
        };
        let (start, end) = self.decoded.posting(k);
        let window_end = self.window_start + self.window.len() as u64;
        if start < self.window_start || end > window_end {
            let last = *self.decoded.postings.last().unwrap_or(&end);
            let len = (last - start).min(RECORDS_WINDOW.max(end - start));
            self.window.resize(len as usize, 0);
            self.index.read(HEADER + start, &mut self.window)?;
            self.window_start = start;
        }
        self.slots.clear();
        let bytes =
            &self.window[(start - self.window_start) as usize..(end - self.window_start) as usize];
        slot_lists::read(bytes, self.index.header.binding.slots, &mut self.slots)?;
        Ok(Some((self.decoded.word(k), &self.slots)))
    }

    /// The length code of every run slot.
    pub(crate) fn lengths(&self) -> Result<Vec<u16>> {
        let mut bytes = vec![0; self.index.header.binding.slots as usize * 2];
        self.index.read(self.index.header.off_lengths, &mut bytes)?;
        let codes = bytes.as_chunks::<2>().0.iter();
        Ok(codes.map(|b| u16::from_le_bytes(*b)).collect())
    }

    /// `next` with the count code of each slot. For a stream read with this
    /// alone: the count records go along with the words.
    pub(crate) fn next_counted(&mut self) -> Result<Option<Counted<'_>>> {
        if self.next()?.is_none() {
            return Ok(None);
        }
        // The length takes five bytes at most.
        let mut at = self.count_bytes(5, true)?;
        let from = at;
        let len = varint(&self.count_window, &mut at)?;
        self.count_at += (at - from) as u64;
        let at = self.count_bytes(len, false)?;
        let data = &self.count_window[at..at + len as usize];
        counts::read_record(data, self.slots.len(), &mut self.codes)?;
        self.count_at += len;
        let k = self.next - 1 - self.decoded.first;
        Ok(Some((self.decoded.word(k), &self.slots, &self.codes)))
    }
    /// Place in `count_window` of the `len` bytes from `count_at`, or of what
    /// the section still has of them.
    fn count_bytes(&mut self, len: u64, fewer: bool) -> Result<usize> {
        let header = &self.index.header;
        let left = (header.off_starts - header.off_counts).saturating_sub(self.count_at);
        if len > left && !fewer {
            return Err(Error::Corrupt("word dictionary count bounds".into()));
        }
        let len = len.min(left);
        let window_end = self.count_start + self.count_window.len() as u64;
        if self.count_at < self.count_start || self.count_at + len > window_end {
            let read = left.min(len.max(RECORDS_WINDOW));
            self.count_window.resize(read as usize, 0);
            let at = header.off_counts + self.count_at;
            self.index.read(at, &mut self.count_window)?;
            self.count_start = self.count_at;
        }
        Ok((self.count_at - self.count_start) as usize)
    }
}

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
    let mut times: HashMap<(String, u32), u32> = HashMap::new();
    let mut lengths = vec![0; index.len()];
    let mut folded = String::new();
    for id in 0..index.len() as u32 {
        if index.deleted(id) {
            continue;
        }
        let stored = index.read_document(id)?;
        stats.documents += 1;
        let mut length = [0u32; 2];
        for (n, field) in [&stored.document.title, &stored.document.text]
            .into_iter()
            .enumerate()
        {
            crate::index::fold_into(field, &mut folded);
            for token in words_of(&folded) {
                length[n] += 1;
                let times = times.entry((token.to_owned(), id)).or_default();
                *times = (*times + 1) | if n == 0 { counts::IN_TITLE } else { 0 };
                let slots = words.entry_ref_or_insert(token);
                if slots.last() != Some(&id) {
                    slots.push(id);
                    stats.word_postings += 1;
                }
            }
        }
        lengths[id as usize] = counts::document_code(length[0] + length[1], length[0]);
    }
    let mut tokens: Vec<(String, Vec<u32>)> = words.into_iter().collect();
    tokens.sort_unstable_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    stats.tokens = tokens.len() as u64;

    let mut postings = Vec::new();
    let (mut text, mut blocks) = (Vec::new(), Vec::new());
    let mut encoder = BlockEncoder::default();
    let mut list = slot_lists::Writer::default();
    let mut grams: BTreeMap<Vec<u8>, Vec<u32>> = BTreeMap::new();
    let mut writer = counts::Writer::new(lengths);
    for (t, (word, slots)) in tokens.iter().enumerate() {
        let codes = slots
            .iter()
            .map(|&s| counts::code(times[&(word.clone(), s)]));
        list.put(slots);
        writer.push(slots, &list.starts, &codes.collect::<Vec<_>>())?;
        postings.extend_from_slice(&list.bytes);
        encoder.push(
            word.as_bytes(),
            list.bytes.len() as u64,
            &mut text,
            &mut blocks,
        )?;
        for g in token_grams(word) {
            grams.entry(g.into_bytes()).or_default().push(t as u32);
        }
    }
    encoder.finish(&mut blocks)?;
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

    let off_text = HEADER + postings.len() as u64;
    let off_blocks = off_text + text.len() as u64;
    let off_gram_postings = off_blocks + blocks.len() as u64;
    let off_gram_directory = off_gram_postings + gram_postings.len() as u64;
    let mut fences = Vec::with_capacity(directory.len() / CHUNK as usize + FENCE_ENTRY as usize);
    for chunk in directory.chunks(GRAM_ENTRY as usize * CHUNK as usize) {
        let mut fence = [0u8; FENCE_ENTRY as usize];
        fence[..1 + MAX_GRAM_BYTES].copy_from_slice(&chunk[..1 + MAX_GRAM_BYTES]);
        fences.extend_from_slice(&fence);
    }
    let off_counts = off_gram_directory + directory.len() as u64 + fences.len() as u64;
    let count_records = writer.out.clone();
    writer.take();
    let [starts, best, lengths] = writer.finish()?;
    let count_parts = [&count_records, &starts, &best, &lengths];
    let data_end = off_counts + count_parts.iter().map(|p| p.len() as u64).sum::<u64>();

    let mut table = Vec::new();
    let mut block = Vec::with_capacity(BLOCK as usize);
    for section in [
        &postings,
        &text,
        &blocks,
        &gram_postings,
        &directory,
        &fences,
        &count_records,
        &starts,
        &best,
        &lengths,
    ] {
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
    h[36..40].copy_from_slice(&FLAG_GRAMS.to_le_bytes());
    h[40..48].copy_from_slice(&binding.sequence.to_le_bytes());
    h[48..56].copy_from_slice(&binding.slots.to_le_bytes());
    h[56..64].copy_from_slice(&stats.tokens.to_le_bytes());
    h[64..72].copy_from_slice(&stats.grams.to_le_bytes());
    h[72..80].copy_from_slice(&off_text.to_le_bytes());
    h[80..88].copy_from_slice(&off_blocks.to_le_bytes());
    h[88..96].copy_from_slice(&off_gram_postings.to_le_bytes());
    h[96..104].copy_from_slice(&off_gram_directory.to_le_bytes());
    h[104..112].copy_from_slice(&data_end.to_le_bytes());
    h[112..116].copy_from_slice(&crc(&table).to_le_bytes());
    h[116..124].copy_from_slice(&off_counts.to_le_bytes());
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
            crate::durable::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?,
        );
        output.write_all(&h)?;
        for section in [
            &postings,
            &text,
            &blocks,
            &gram_postings,
            &directory,
            &fences,
            &count_records,
            &starts,
            &best,
            &lengths,
            &table,
        ] {
            output.write_all(section)?;
        }
        let file = output.into_inner().map_err(|e| Error::Io(e.into_error()))?;
        crate::durable::sync(&file)?;
        drop(file);
        #[cfg(test)]
        if let Some(marker) = std::env::var_os("FDB_TEST_WORDS_MARKER") {
            std::fs::write(marker, "temporary")?;
            loop {
                std::thread::park();
            }
        }
        crate::durable::rename(&temporary, path)?;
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
            // Runs without a dictionary; the child builds one.
            let mut db = Database::open_with_options(
                &dir,
                crate::Options {
                    derived_indexes: false,
                    ..crate::Options::default()
                },
            )
            .unwrap();
            db.commit(vec![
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

#[cfg(test)]
mod format_tests {
    use super::*;
    use crate::segment::words_build::{WordGroups, write_sorted};

    struct Listed {
        items: Vec<(Vec<u8>, Vec<u32>)>,
        at: usize,
    }
    impl WordGroups for Listed {
        fn advance(&mut self) -> Result<bool> {
            self.at = self.at.wrapping_add(1);
            Ok(self.at < self.items.len())
        }
        fn word(&self) -> &[u8] {
            &self.items[self.at].0
        }
        fn slots(&self) -> &[u32] {
            &self.items[self.at].1
        }
        fn counts(&self) -> &[u8] {
            const CODES: [u8; 160] = {
                let mut codes = [0; 160];
                let mut n = 0;
                while n < 160 {
                    codes[n] = if n % 3 == 1 { (n % 16) as u8 } else { 0 };
                    n += 1;
                }
                codes
            };
            &CODES[..self.slots().len()]
        }
        fn lengths(&mut self, slots: usize) -> Result<Vec<u16>> {
            Ok((0..slots as u32)
                .map(|n| counts::document_code(n * 9, n % 4))
                .collect())
        }
    }

    const BINDING: Binding = Binding {
        run: 7,
        end: 9,
        checksum: 11,
        sequence: 13,
        slots: 500,
    };

    /// Sorted words with long shared prefixes, prefixes of other words,
    /// multi-byte characters and words longer than one short read, each with
    /// a deterministic slot list.
    fn words() -> Vec<(Vec<u8>, Vec<u32>)> {
        let long = "uzun".repeat(12);
        let stems = [
            "k",
            "ka",
            "kar",
            "kara",
            "karaca",
            "karadeniz",
            "çok",
            "çökmek",
            "ğ",
            "z",
        ];
        let mut words: Vec<String> = stems.iter().map(|s| (*s).to_owned()).collect();
        for (n, stem) in stems.iter().chain([&long.as_str()]).enumerate() {
            for i in 0..(17 + n * 9) {
                words.push(format!("{stem}{i}"));
            }
        }
        words.push(long);
        words.sort();
        words.dedup();
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        words
            .into_iter()
            .map(|w| {
                let mut slots = Vec::new();
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                let mut slot = (state >> 40) as u32 % 50;
                for _ in 0..1 + (state >> 20) % 12 {
                    slots.push(slot);
                    state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                    slot += 1 + (state >> 50) as u32 % 40;
                    if u64::from(slot) >= BINDING.slots {
                        break;
                    }
                }
                (w.into_bytes(), slots)
            })
            .collect()
    }

    fn write(dir: &Path, name: &str, grams: bool) -> std::path::PathBuf {
        let path = dir.join(name);
        let mut source = Listed {
            items: words(),
            at: usize::MAX,
        };
        write_sorted(&mut source, &path, BINDING, 4096, grams).unwrap();
        path
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("siftwake-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Recompute the block checksums, the table checksum and the header
    /// checksum, so only the decoder's own checks see a change.
    fn reseal(bytes: &mut [u8]) {
        let data_end = u64_at(bytes, 104) as usize;
        let (header, block) = (HEADER as usize, BLOCK as usize);
        let blocks = (data_end - header).div_ceil(block);
        for n in 0..blocks {
            let start = header + n * block;
            let c = crc(&bytes[start..(start + block).min(data_end)]);
            bytes[data_end + n * 4..data_end + n * 4 + 4].copy_from_slice(&c.to_le_bytes());
        }
        let table = crc(&bytes[data_end..data_end + blocks * 4]);
        bytes[112..116].copy_from_slice(&table.to_le_bytes());
        let h = crc(&bytes[..124]);
        bytes[124..128].copy_from_slice(&h.to_le_bytes());
    }

    #[test]
    fn one_slot_out_of_order_is_found_wherever_it_is() {
        for count in [0, 1, 2, 3, 255, 256, 257, 258, 512, 513, 700] {
            let slots: Vec<u32> = (0..count).map(|n| n * 2).collect();
            assert!(ascending(&slots), "{count}");
            for at in 1..count as usize {
                for value in [slots[at - 1], 0] {
                    let mut wrong = slots.clone();
                    wrong[at] = value;
                    assert!(!ascending(&wrong), "{count} {at}");
                }
            }
        }
    }
    #[test]
    fn slots_sorted_by_marking_equal_a_plain_sort() {
        let mut state = 7u64;
        for limit in [1usize, 63, 64, 65, 1000, 40_000] {
            for count in [0, 1, 2, limit / 32, limit / 32 + 1, limit, limit * 3] {
                let mut slots: Vec<u32> = (0..count)
                    .map(|_| {
                        state = state
                            .wrapping_mul(6_364_136_223_846_793_005)
                            .wrapping_add(1);
                        ((state >> 33) % limit as u64) as u32
                    })
                    .collect();
                slots.extend(slots.last().copied());
                let mut plain = slots.clone();
                plain.sort_unstable();
                plain.dedup();
                sort_slots(&mut slots, limit);
                assert_eq!(slots, plain, "{limit} {count}");
                sort_slots(&mut slots, limit);
                assert_eq!(slots, plain, "{limit} {count}");
            }
        }
    }
    #[test]
    fn dense_sorted_lists_are_the_same_at_every_length_and_wide_gap() {
        for count in 1..40usize {
            for wide in 0..=count {
                // A gap of two bytes at `wide`, one byte everywhere else.
                let mut values = Vec::new();
                let mut value = 3u32;
                for n in 0..count {
                    value += if n == wide { 200 } else { 1 + n as u32 % 127 };
                    values.push(value);
                }
                let mut bytes = Vec::new();
                put_sorted(&mut bytes, &values);
                let read = |bytes: &[u8], limit: u32| {
                    let (mut at, mut out) = (0, Vec::new());
                    read_sorted(bytes, &mut at, count as u64, limit.into(), &mut out)
                        .map(|()| (at, out))
                };
                assert_eq!(read(&bytes, value + 1).unwrap(), (bytes.len(), values));
                // The last value is out of bounds, the list is cut, or two
                // values are the same.
                assert!(read(&bytes, value).is_err());
                assert!(read(&bytes[..bytes.len() - 1], value + 1).is_err());
                for n in 1..bytes.len() {
                    if bytes[n] < 0x80 && bytes[n - 1] < 0x80 {
                        let gap = std::mem::replace(&mut bytes[n], 0);
                        assert!(read(&bytes, value + 1).is_err());
                        bytes[n] = gap;
                    }
                }
            }
        }
    }

    #[test]
    fn sorted_lists_decode_every_gap_width_and_refuse_damage() {
        // One-byte, two-byte and multi-byte gaps, after a leading byte that
        // `at` must skip.
        let values = [
            0u32,
            1,
            127,
            128,
            255,
            16_384,
            16_385,
            3_000_000,
            u32::MAX - 2,
        ];
        let mut bytes = vec![0xee];
        put_sorted(&mut bytes, &values);
        bytes.push(0xee);
        let (mut at, mut out) = (1, vec![7]);
        read_sorted(
            &bytes,
            &mut at,
            values.len() as u64,
            u64::from(u32::MAX),
            &mut out,
        )
        .unwrap();
        assert_eq!(out[1..], values);
        assert_eq!(at, bytes.len() - 1);
        let mut at = 1;
        read_sorted(&bytes, &mut at, 0, 1, &mut out).unwrap();
        assert_eq!(at, 1);

        let refused = |bytes: &[u8], count: u64, limit: u64| {
            read_sorted(bytes, &mut 0, count, limit, &mut Vec::new()).is_err()
        };
        // Bounds: the first value, a later one, and a sum past u64::MAX.
        assert!(refused(&[5], 1, 5));
        assert!(refused(&[1, 4], 2, 5));
        let mut huge = vec![1];
        put_varint(&mut huge, u64::MAX);
        assert!(refused(&huge, 2, u64::MAX));
        // A zero gap, more values than bytes, a cut and an endless varint.
        assert!(refused(&[1, 0], 2, 10));
        assert!(refused(&[1, 2], 3, 10));
        assert!(refused(&[1, 0x80], 2, 1 << 20));
        assert!(refused(&[1, 0x80, 0x80], 2, 1 << 20));
        assert!(refused(&[0xff; 12], 1, u64::MAX));
    }

    #[test]
    fn streamed_intersection_matches_a_set_intersection_and_refuses_damage() {
        // Gaps of one, two and three bytes; candidates around, inside and
        // past the list.
        let list: Vec<u32> = (0..3000u32)
            .map(|i| i * 3 + (i / 100) * 200 + (i / 1000) * 20_000)
            .collect();
        let mut bytes = Vec::new();
        put_sorted(&mut bytes, &list);
        let limit = u64::from(*list.last().unwrap()) + 1;
        let cases: Vec<Vec<u32>> = vec![
            Vec::new(),
            vec![0],
            vec![1, 2, 4, 5],
            (0..limit as u32 + 50).step_by(7).collect(),
            (0..limit as u32).collect(),
            vec![*list.last().unwrap()],
            vec![*list.last().unwrap() + 1],
            list.iter().step_by(13).copied().collect(),
        ];
        for tokens in cases {
            let mut kept = tokens.clone();
            retain_sorted(&bytes, list.len() as u64, limit, &mut kept).unwrap();
            let expected: Vec<u32> = tokens
                .iter()
                .copied()
                .filter(|t| list.binary_search(t).is_ok())
                .collect();
            assert_eq!(kept, expected);
        }

        let refused = |bytes: &[u8], count: u64, limit: u64, tokens: &[u32]| {
            retain_sorted(bytes, count, limit, &mut tokens.to_vec()).is_err()
        };
        // Count: zero, or more values than bytes.
        assert!(refused(&[1], 0, 10, &[1]));
        assert!(refused(&[1, 2], 3, 10, &[9]));
        // Bounds of the first and a later value; a zero gap.
        assert!(refused(&[5], 1, 5, &[1]));
        assert!(refused(&[1, 4], 2, 5, &[9]));
        assert!(refused(&[1, 0], 2, 10, &[9]));
        // A cut varint, and a fully decoded list that leaves bytes over.
        assert!(refused(&[1, 0x80], 2, 1 << 20, &[9]));
        assert!(refused(&[1, 2, 3], 2, 10, &[9]));
        // Decoding stops past the last candidate: a damaged tail is not read.
        retain_sorted(&[1, 1, 0], 3, 10, &mut vec![1]).unwrap();
    }

    /// Characters of one to four bytes, so that the grams of a pair begin, end
    /// and cross directory chunks.
    #[test]
    fn two_characters_are_found_in_the_gram_lists_as_by_a_scan() {
        let dir = scratch("gram-pairs");
        let letters: Vec<char> = "09abkzçğıжя漢語𠀀𠀁".chars().collect();
        assert!(letters.iter().all(|c| c.is_alphanumeric()));
        let mut state = 5u64;
        let mut next = |below: usize| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 33) as usize % below
        };
        // Few letters in front, so that some chunks hold one of them only.
        let mut words: Vec<String> = (0..12_000)
            .map(|n| {
                let first = letters[next(if n % 3 == 0 { 15 } else { 4 })];
                (0..next(6)).fold(first.to_string(), |w, _| w + &letters[next(15)].to_string())
            })
            .collect();
        words.sort();
        words.dedup();
        let items: Vec<_> = (words.iter())
            .map(|w| (w.clone().into_bytes(), vec![1u32]))
            .collect();
        let load = |name: &str, grams| {
            let path = dir.join(name);
            let mut source = Listed {
                items: items.clone(),
                at: usize::MAX,
            };
            write_sorted(&mut source, &path, BINDING, 4096, grams).unwrap();
            WordIndex::load(&path, BINDING).unwrap()
        };
        let inside = load("full.words.idx", true);
        let mut beside = load("records.words.idx", false);
        let grams = dir.join("records.grams.idx");
        crate::segment::words_build::build_grams_with(&beside, &grams, 1 << 20, u64::MAX).unwrap();
        beside.attach_grams(GramFile::load(&grams, &beside).unwrap());
        assert!(inside.fences().unwrap().len() > 15);
        for a in &letters {
            for b in &letters {
                let pair = format!("{a}{b}");
                let want = inside.scan_containing(&pair, u32::MAX).unwrap().unwrap();
                assert!(!want.is_empty());
                let n = want.len() as u32;
                for w in [&inside, &beside] {
                    let found = |most| w.containing_pair(&pair, most).unwrap();
                    assert_eq!(found(u32::MAX).as_ref(), Some(&want), "{pair}");
                    assert_eq!(found(n).as_ref(), Some(&want), "{pair}");
                    assert!(found(n - 1).is_none() && found(0).is_none(), "{pair}");
                }
            }
        }
        for absent in ["qq", "aq", "qa", "ÿÿ"] {
            let found = inside.containing_pair(absent, u32::MAX).unwrap();
            assert_eq!(found, Some(vec![]), "{absent}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn memory_and_spilled_gram_files_are_the_same_bytes() {
        let dir = scratch("gram-paths");
        let expected = words();
        let records = write(&dir, "records.words.idx", false);
        let w = WordIndex::load(&records, BINDING).unwrap();
        let memory = dir.join("memory.grams.idx");
        let spilled = dir.join("spilled.grams.idx");
        crate::segment::words_build::build_grams_with(&w, &memory, 1 << 20, u64::MAX).unwrap();
        // A budget this small spills many sorted runs.
        crate::segment::words_build::build_grams_with(&w, &spilled, 4096, 0).unwrap();
        assert_eq!(
            std::fs::read(&memory).unwrap(),
            std::fs::read(&spilled).unwrap()
        );
        let mut w = WordIndex::load(&records, BINDING).unwrap();
        w.attach_grams(GramFile::load(&memory, &w).unwrap());
        for term in ["ara", "aca", "deniz", "uzunuzun", "çok1", "ğ1x", "qqq"] {
            let tokens = w
                .plan_for(term, crate::Match::Substring)
                .unwrap()
                .map(|p| p.tokens);
            let want: Vec<u32> = expected
                .iter()
                .enumerate()
                .filter(|(_, (word, _))| std::str::from_utf8(word).unwrap().contains(term))
                .map(|(n, _)| n as u32)
                .collect();
            if let Some(tokens) = tokens {
                assert_eq!(tokens, want, "{term}");
            }
        }
    }

    #[test]
    fn front_coded_blocks_round_trip_and_answer_like_a_sorted_list() {
        let dir = scratch("word-blocks");
        let expected = words();
        assert!(expected.len() as u32 > 10 * WORDS_PER_BLOCK);
        for (name, grams) in [("records.words.idx", false), ("full.words.idx", true)] {
            let w = WordIndex::load(&write(&dir, name, grams), BINDING).unwrap();
            assert_eq!(w.tokens(), expected.len() as u64);
            assert_eq!(w.has_grams(), grams);
            let mut records = w.records();
            for (word, slots) in &expected {
                let (got, got_slots) = records.next().unwrap().unwrap();
                assert_eq!((got, got_slots), (word.as_slice(), slots.as_slice()));
            }
            assert!(records.next().unwrap().is_none());
            let mut records = w.records();
            for (word, _) in &expected {
                assert_eq!(records.next_word().unwrap().unwrap(), word.as_slice());
            }
            assert!(records.next_word().unwrap().is_none());

            // Substrings: the word scan without gram lists, the gram lists
            // with them. Occurrences in shared prefixes, across the shared
            // boundary and repeated ones.
            for term in [
                "a", "ar", "ara", "aca", "deniz", "1", "11", "0", "zun", "uzunuzun", "nu", "ök",
                "çok1", "k", "q", "ğ1",
            ] {
                let Some(plan) = w.plan_for(term, crate::Match::Substring).unwrap() else {
                    assert!(grams, "{term}");
                    continue;
                };
                let mut want: Vec<u32> = expected
                    .iter()
                    .filter(|(w, _)| std::str::from_utf8(w).unwrap().contains(term))
                    .flat_map(|(_, s)| s.iter().copied())
                    .collect();
                want.sort_unstable();
                want.dedup();
                let got = w
                    .term_slots(term, &plan, None, crate::Match::Substring)
                    .unwrap();
                assert_eq!(got, want, "{term}");
                let late = w.late_plan(term).unwrap().unwrap();
                let mode = crate::Match::Substring;
                assert_eq!(w.term_slots(term, &late, None, mode).unwrap(), want);
                // Bounded: the same slots, or none of them.
                for most in [0, 1, 50, 1 << 40] {
                    let few = w.slots_within(term, &late, None, mode, most).unwrap();
                    assert!(few.is_none_or(|few| few == want), "{term} {most}");
                }
            }

            // Every prefix of every word, and terms between and past them.
            let mut terms: Vec<String> = vec!["a".into(), "kb".into(), "zz".into(), "ü".into()];
            for (word, _) in &expected {
                let word = std::str::from_utf8(word).unwrap();
                for (i, _) in word.char_indices().skip(1) {
                    terms.push(word[..i].to_owned());
                }
                terms.push(word.to_owned());
                terms.push(format!("{word}0"));
            }
            terms.sort();
            terms.dedup();
            for term in &terms {
                let t = term.as_bytes();
                let start = expected.partition_point(|(w, _)| w.as_slice() < t) as u32;
                let end =
                    expected.partition_point(|(w, _)| w.as_slice() < t || w.starts_with(t)) as u32;
                assert_eq!(w.prefix_range(term).unwrap(), start..end, "{term}");
                assert_eq!(w.prefix_range_bisect(term).unwrap(), start..end, "{term}");
                let exact = expected.binary_search_by(|(w, _)| w.as_slice().cmp(t));
                let want = exact.map_or(start..start, |n| n as u32..n as u32 + 1);
                assert_eq!(w.exact_word(term).unwrap(), want, "{term}");
                for mode in [crate::Match::Word, crate::Match::Prefix] {
                    // One-character terms go to the gram lists when present.
                    let Some(plan) = w.plan_for(term, mode).unwrap() else {
                        assert!(grams && term.chars().nth(1).is_none(), "{term}");
                        continue;
                    };
                    let mut want: Vec<u32> = expected
                        .iter()
                        .filter(|(w, _)| {
                            let w = std::str::from_utf8(w).unwrap();
                            w.contains(term.as_str()) && crate::index::term_in(w, term, mode)
                        })
                        .flat_map(|(_, s)| s.iter().copied())
                        .collect();
                    want.sort_unstable();
                    want.dedup();
                    assert_eq!(w.term_slots(term, &plan, None, mode).unwrap(), want);
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Prefix ranges longer than one search window end at every position of
    /// a block, past the galloping probes; each equals the sorted answer.
    #[test]
    fn long_prefix_ranges_end_anywhere_in_a_block() {
        let dir = scratch("word-blocks-long");
        // Long tails make a window of blocks exceed its byte limit, so the
        // search continues past a partial window.
        let long = "ğ".repeat(40);
        let cases = (2040..2070)
            .chain([3000, 4111, 9007])
            .map(|c| (c, ""))
            .chain([
                (1500, long.as_str()),
                (2051, long.as_str()),
                (5003, long.as_str()),
            ]);
        for (n, (count, tail)) in cases.enumerate() {
            let mut items = vec![(b"a".to_vec(), vec![0])];
            for i in 0..count {
                items.push((format!("b{i:05}{tail}").into_bytes(), vec![i % 500]));
            }
            items.push((b"c".to_vec(), vec![1]));
            let path = dir.join(format!("{n}.words.idx"));
            let mut source = Listed {
                items: items.clone(),
                at: usize::MAX,
            };
            write_sorted(&mut source, &path, BINDING, 4096, false).unwrap();
            let w = WordIndex::load(&path, BINDING).unwrap();
            for term in [
                "b", "b0", "b02", "b020", "b0204", "b03", "b09", "b1", "c", "bz",
            ] {
                let t = term.as_bytes();
                let start = items.partition_point(|(w, _)| w.as_slice() < t) as u32;
                let end =
                    items.partition_point(|(w, _)| w.as_slice() < t || w.starts_with(t)) as u32;
                assert_eq!(w.prefix_range(term).unwrap(), start..end, "{count} {term}");
            }
            if count == 9007 || !tail.is_empty() {
                // Every word, so some search ends at each position of a
                // probed block.
                for (id, (word, _)) in items.iter().enumerate() {
                    let term = std::str::from_utf8(word).unwrap();
                    let id = id as u32;
                    assert_eq!(w.exact_word(term).unwrap(), id..id + 1, "{term}");
                }
            }
            drop(w);
            std::fs::remove_file(&path).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A damaged word block, block table or slot list with valid checksums
    /// is an error or a different answer, never a panic or a hang.
    #[test]
    fn damaged_blocks_with_valid_checksums_never_panic() {
        let dir = scratch("word-blocks-damage");
        for grams in [false, true] {
            let (refused, tried) = damage(&write(&dir, "records.words.idx", grams));
            // Most damage is caught by the decoder's own checks. Few of the
            // gram lists are read here.
            assert!(grams || refused * 2 > tried, "{refused} of {tried}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// A whole list, read bit by bit.
    fn parts(w: &WordIndex, mut rest: Rest) -> Result<Vec<u32>> {
        let mut all = Vec::new();
        loop {
            let part = w.read_part(&mut rest)?;
            if part.is_empty() {
                return Ok(all);
            }
            all.extend(part);
        }
    }
    fn damage(path: &Path) -> (usize, usize) {
        let original = std::fs::read(path).unwrap();
        let data_end = u64_at(&original, 104);
        let step = ((data_end - HEADER) / 300).max(1);
        let terms = [
            "k", "ka", "ar", "kara", "karaca1", "çok", "z", "uzunuzun", "a", "zz",
        ];
        let (mut refused, mut tried) = (0, 0);
        for at in (HEADER..data_end).step_by(step as usize) {
            for flip in [0x01u8, 0x80] {
                let mut bytes = original.clone();
                bytes[at as usize] ^= flip;
                reseal(&mut bytes);
                std::fs::write(path, &bytes).unwrap();
                tried += 1;
                let Ok(w) = WordIndex::load(path, BINDING) else {
                    refused += 1;
                    continue;
                };
                let mut failed = false;
                let mut records = w.records();
                records.lengths().unwrap();
                loop {
                    match records.next_counted() {
                        Ok(Some(_)) => {}
                        Ok(None) => break,
                        Err(_) => {
                            failed = true;
                            break;
                        }
                    }
                }
                for term in terms {
                    for mode in [
                        crate::Match::Word,
                        crate::Match::Prefix,
                        crate::Match::Substring,
                    ] {
                        match w.plan_for(term, mode) {
                            Ok(Some(plan)) => {
                                let whole = w.term_slots(term, &plan, None, mode);
                                if let Some(rest) = plan.one_list() {
                                    let parts = parts(&w, rest);
                                    assert_eq!(parts.is_err(), whole.is_err(), "{at} {term}");
                                    assert!(
                                        parts.is_err()
                                            || parts.ok() == whole.as_ref().ok().cloned()
                                    );
                                }
                                failed |= whole.is_err();
                            }
                            Ok(None) => {}
                            Err(_) => failed = true,
                        }
                    }
                    failed |= read_relevance(&w, term).is_err();
                }
                refused += usize::from(failed);
            }
        }
        (refused, tried)
    }

    /// Every read of a search by relevance; slots stay below the run's.
    fn read_relevance(w: &WordIndex, term: &str) -> Result<()> {
        use relevance::{Parts, ShortLists};
        let slots = w.slots() as u32;
        let mut lengths = w.document_lengths();
        for parts in [Parts::Start, Parts::Inside] {
            let mut words = w.term_words(term, parts, &mut Decoded::default())?;
            if words.is_unread() {
                words.set_inside(w.read_inside(term, &words)?);
            }
            let bests = w.part_bests(&words)?;
            let mut lists = w.part_lists(term, &words, &bests, |_| true)?;
            lists.extend(words.whole);
            let mut each = |slot: u32, code: u8| {
                assert!(slot < slots && code < 16);
                lengths.of(slot);
            };
            for list in &lists {
                let mut postings = w.open_list(list)?;
                postings.hold(postings.blocks())?;
                for b in 0..postings.blocks() {
                    postings.block(b, &mut each)?;
                }
            }
            let mut reader = ShortLists::default();
            for list in lists.iter().filter(|l| l.is_short()) {
                reader.read(w, list, |slot| slot < slots, &mut each)?;
            }
        }
        lengths.check()
    }

    /// A dictionary of the previous version is ignored, so the run is
    /// rebuilt; nothing reads its layout.
    #[test]
    fn previous_version_is_refused() {
        let dir = scratch("word-blocks-version");
        let path = write(&dir, "full.words.idx", true);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[..8].copy_from_slice(b"SWWRD006");
        bytes[8..12].copy_from_slice(&6u32.to_le_bytes());
        reseal(&mut bytes);
        std::fs::write(&path, &bytes).unwrap();
        assert!(matches!(
            WordIndex::load(&path, BINDING),
            Err(Error::Corrupt(m)) if m.contains("header/version")
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
