//! How often each word is in each document, for the best documents first.
//!
//! A section of the word dictionary (`words.rs`) that only searches by
//! relevance read. Its parts, in file order:
//!
//! - one record per word, in word order: the record's length, then the codes
//!   of the word's slots. A record of length 0 means "once, in the text" for
//!   every slot. More than `BLOCK` slots start with a table of the blocks:
//!   last slot, start in the slot list, start of the codes, best score.
//! - the start of every 16th record, then the length of all records;
//! - the best score of each word, rounded up to a byte;
//! - one length code per run slot.
//!
//! The codes of a block are a bit per slot, "not once in the text", and four
//! bits for each slot with that bit: the count in eight steps, and whether
//! the title has the word. Scores are of one word in one document, without
//! the word's weight, which depends on the whole snapshot. They are stored,
//! so any change to the formula below needs a new dictionary version.
use super::{Error, Result};

/// Slots per block.
pub(super) const BLOCK: usize = 128;
/// Bytes of one block table entry.
pub(super) const ENTRY: usize = 16;
/// Records per stored start.
pub(super) const GROUP: u64 = 16;
/// A slot is kept with its code in one u32 while a dictionary is built.
pub(super) const MAX_SLOTS: u64 = 1 << 28;
/// Marks a count that has an occurrence in the title.
pub(super) const IN_TITLE: u32 = 1 << 31;

/// Counts the eight steps stand for.
const VALUES: [f32; 8] = [1.0, 2.0, 3.0, 4.5, 7.0, 11.5, 20.0, 40.0];
/// Words of a document whose length neither helps nor harms.
const AVERAGE: f32 = 400.0;
const AVERAGE_TITLE: f32 = 3.0;
const K1: f32 = 1.2;
const B: f32 = 0.75;
/// What an occurrence in the title weighs against one in the text.
const TITLE: f32 = 2.0;
/// Above every score: less than 1 from the text, 1.25 from a title of one
/// word.
pub(crate) const MOST: f32 = 2.26;
/// Best scores of words are bytes in these steps.
const SCALE: f32 = 255.0 / MOST;

/// Four bits for a count: its step, and 8 for a word of the title.
pub(super) fn code(count: u32) -> u8 {
    let step = match count & !IN_TITLE {
        0 | 1 => 0,
        2 => 1,
        3 => 2,
        4 | 5 => 3,
        6..=8 => 4,
        9..=14 => 5,
        15..=25 => 6,
        _ => 7,
    };
    step | if count & IN_TITLE != 0 { 8 } else { 0 }
}
/// Occurrences in two parts of one document, close to `code` of the sum.
pub(super) fn join(a: u8, b: u8) -> u8 {
    let sum = VALUES[usize::from(a & 7)] + VALUES[usize::from(b & 7)];
    code(sum as u32) | (a | b) & 8
}
/// Adds the occurrences of `add` to `count`.
pub(super) fn add(count: u32, add: u32) -> u32 {
    let sum = (count & !IN_TITLE).saturating_add(add & !IN_TITLE);
    sum.min(!IN_TITLE) | (count | add) & IN_TITLE
}

/// A length with three bits after its first: at most an eighth too short.
fn length_code(words: u32) -> u8 {
    if words < 8 {
        return words as u8;
    }
    let shift = words.ilog2() - 3;
    ((shift + 1) << 3) as u8 | (words >> shift & 7) as u8
}
fn length(code: u8) -> u32 {
    let (shift, low) = (u32::from(code >> 3), u32::from(code & 7));
    match shift {
        0 => low,
        1..=29 => (8 | low) << (shift - 1),
        _ => u32::MAX,
    }
}
/// Words of a document, up to an eighth too few.
pub(crate) fn document_words(document: u16) -> u32 {
    length(document as u8)
}
/// What a document's length says: a code of all its words, and the words of
/// its title (255 at most) in the high byte.
pub(super) fn document_code(words: u32, title: u32) -> u16 {
    u16::from(length_code(words)) | (title.min(255) as u16) << 8
}

/// The score of a word in a document, from the two codes.
#[derive(Clone, Copy)]
pub(crate) struct Scores(&'static Tables);
struct Tables {
    text: [[f32; 8]; 256],
    title: [f32; 256],
}
impl Scores {
    pub(crate) fn new() -> Self {
        static TABLES: std::sync::OnceLock<Box<Tables>> = std::sync::OnceLock::new();
        Self(TABLES.get_or_init(|| {
            let norm = |words: f32, average: f32| K1 * (1.0 - B + B * words / average);
            Box::new(Tables {
                text: std::array::from_fn(|code| {
                    let norm = norm(length(code as u8) as f32, AVERAGE);
                    VALUES.map(|n| n / (n + norm))
                }),
                title: std::array::from_fn(|words| {
                    // A title with the word has at least one.
                    TITLE / (1.0 + norm(words.max(1) as f32, AVERAGE_TITLE))
                }),
            })
        }))
    }
    #[inline(always)]
    pub(crate) fn of(self, document: u16, code: u8) -> f32 {
        let text = self.0.text[usize::from(document & 255)][usize::from(code & 7)];
        if code & 8 != 0 {
            text + self.0.title[usize::from(document >> 8)]
        } else {
            text
        }
    }
}
/// A score rounded up to a byte.
fn rounded(score: f32) -> u8 {
    (score * SCALE).ceil() as u8
}
pub(crate) fn bound(byte: u8) -> f32 {
    // A little more: the division may round down.
    f32::from(byte) / SCALE * (1.0 + 1e-6)
}

fn put_varint(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}
fn varint_len(value: u32) -> u32 {
    (32 - (value | 1).leading_zeros()).div_ceil(7)
}

/// Writes the records of one dictionary; buffers are kept from word to word.
pub(super) struct Writer {
    lengths: Vec<u16>,
    scores: Scores,
    codes: Vec<u8>,
    entries: Vec<u8>,
    /// Records not taken yet.
    pub(super) out: Vec<u8>,
    /// Bytes of the records before `out`.
    taken: u64,
    words: u64,
    starts: Vec<u8>,
    best: Vec<u8>,
}
impl Writer {
    /// `lengths`: the code of each run slot.
    pub(super) fn new(lengths: Vec<u16>) -> Self {
        Self {
            lengths,
            scores: Scores::new(),
            codes: Vec::new(),
            entries: Vec::new(),
            out: Vec::new(),
            taken: 0,
            words: 0,
            starts: Vec::new(),
            best: Vec::new(),
        }
    }
    /// The next word's ascending slots, all below the run's, with their codes.
    pub(super) fn push(&mut self, slots: &[u32], codes: &[u8]) -> Result<()> {
        if slots.len() != codes.len() || slots.is_empty() {
            return Err(Error::Corrupt("word dictionary count input".into()));
        }
        if self.words.is_multiple_of(GROUP) {
            self.put_start()?;
        }
        self.words += 1;
        let long = slots.len() > BLOCK;
        // Most words: once in the text of a few documents.
        if !long && codes.iter().all(|&c| c == 0) {
            let mut best = 0f32;
            for &slot in slots {
                let score = self.scores.of(self.document(slot)?, 0);
                if score > best {
                    best = score;
                }
            }
            self.best.push(rounded(best));
            self.out.push(0);
            return Ok(());
        }
        self.codes.clear();
        self.entries.clear();
        let (mut list, mut previous, mut best) = (varint_len(slots.len() as u32), 0, 0f32);
        for (slots, codes) in slots.chunks(BLOCK).zip(codes.chunks(BLOCK)) {
            let (list_start, start) = (list, self.codes.len());
            let mut block_best = 0f32;
            self.codes.resize(start + slots.len().div_ceil(8), 0);
            let mut half = false;
            for (i, (&slot, &code)) in slots.iter().zip(codes).enumerate() {
                if long {
                    list += varint_len(slot - previous);
                    previous = slot;
                }
                let score = self.scores.of(self.document(slot)?, code);
                if score > block_best {
                    block_best = score;
                }
                if code != 0 {
                    self.codes[start + i / 8] |= 1 << (i % 8);
                    if half {
                        *self.codes.last_mut().unwrap() |= code << 4;
                    } else {
                        self.codes.push(code);
                    }
                    half = !half;
                }
            }
            best = best.max(block_best);
            if long {
                for v in [previous, list_start, start as u32] {
                    self.entries.extend_from_slice(&v.to_le_bytes());
                }
                self.entries.extend_from_slice(&block_best.to_le_bytes());
            }
        }
        self.best.push(rounded(best));
        let len = u32::try_from(self.entries.len() + self.codes.len())
            .map_err(|_| Error::Invalid("word dictionary count record".into()))?;
        put_varint(&mut self.out, len);
        self.out.extend_from_slice(&self.entries);
        self.out.extend_from_slice(&self.codes);
        Ok(())
    }
    #[inline(always)]
    fn document(&self, slot: u32) -> Result<u16> {
        match self.lengths.get(slot as usize) {
            Some(&code) => Ok(code),
            None => Err(Error::Corrupt("word dictionary count slot".into())),
        }
    }
    fn put_start(&mut self) -> Result<()> {
        let at = u32::try_from(self.taken + self.out.len() as u64)
            .map_err(|_| Error::Invalid("word dictionary count bytes".into()))?;
        self.starts.extend_from_slice(&at.to_le_bytes());
        Ok(())
    }
    /// The records in `out` were written elsewhere.
    pub(super) fn take(&mut self) {
        self.taken += self.out.len() as u64;
        self.out.clear();
    }
    /// The parts after the records, once all of those were taken.
    pub(super) fn finish(mut self) -> Result<[Vec<u8>; 3]> {
        self.put_start()?;
        let lengths = self.lengths.iter().flat_map(|v| v.to_le_bytes()).collect();
        Ok([self.starts, self.best, lengths])
    }
}

/// The codes of `out.len()` slots from the start of `data`; the bytes read.
pub(super) fn read_codes(data: &[u8], out: &mut [u8]) -> Result<usize> {
    let bad = || Error::Corrupt("word dictionary count codes".into());
    out.fill(0);
    let n = out.len();
    let (bits, codes) = data.split_at_checked(n.div_ceil(8)).ok_or_else(bad)?;
    let mut read = 0;
    for (at, &byte) in bits.iter().enumerate() {
        let mut byte = byte;
        while byte != 0 {
            let slot = at * 8 + byte.trailing_zeros() as usize;
            byte &= byte - 1;
            let pair = *codes.get(read / 2).ok_or_else(bad)?;
            *out.get_mut(slot).ok_or_else(bad)? = pair >> (read % 2 * 4) & 15;
            read += 1;
        }
    }
    Ok(bits.len() + read.div_ceil(2))
}

/// The codes of a whole record of `count` slots.
pub(super) fn read_record(data: &[u8], count: usize, out: &mut Vec<u8>) -> Result<()> {
    out.clear();
    out.resize(count, 0);
    if data.is_empty() && count <= BLOCK {
        return Ok(());
    }
    let mut at = if count > BLOCK {
        count.div_ceil(BLOCK) * ENTRY
    } else {
        0
    };
    for codes in out.chunks_mut(BLOCK) {
        let rest = data.get(at..).unwrap_or_default();
        at += read_codes(rest, codes)?;
    }
    if at != data.len() {
        return Err(Error::Corrupt("word dictionary count record".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_score_is_below_the_most_and_its_byte_is_not_less() {
        let scores = Scores::new();
        for document in 0..=u16::MAX {
            for code in 0..16 {
                let s = scores.of(document, code);
                assert!(s > 0.0 && s < MOST, "{document} {code}: {s}");
                assert!(bound(rounded(s)) >= s);
            }
        }
    }

    #[test]
    fn lengths_keep_their_order_and_most_of_their_size() {
        let mut last = 0;
        for words in (0..5_000).chain((13..32).flat_map(|n| [(1 << n) - 1, 1 << n, (1 << n) + 9])) {
            let code = length_code(words);
            let kept = length(code);
            assert!(code >= last && kept <= words && words - kept <= words / 8);
            last = code;
        }
        assert_eq!(length(length_code(u32::MAX)), 15 << 28);
    }

    #[test]
    fn counts_add_up_without_losing_the_title() {
        assert_eq!(add(3, 4), 7);
        assert_eq!(add(IN_TITLE | 3, 1), IN_TITLE | 4);
        assert_eq!(add(1, IN_TITLE | 1), IN_TITLE | 2);
        assert_eq!(add(!IN_TITLE, 5), !IN_TITLE);
        for a in 1..60 {
            for b in 1..60 {
                let (got, want) = (join(code(a), code(b)), code(a + b));
                assert!(got.abs_diff(want) <= 1, "{a} {b}");
            }
        }
        assert_eq!(join(code(IN_TITLE | 1), 0), code(IN_TITLE | 2));
    }

    #[test]
    fn records_read_back_and_refuse_every_cut() {
        for count in [1usize, 2, 7, 8, 9, 127, 128, 129, 256, 300] {
            for pattern in 0..4u32 {
                let slots: Vec<u32> = (0..count as u32).map(|n| n * 3).collect();
                let codes: Vec<u8> = (0..count as u32)
                    .map(|n| match pattern {
                        0 => 0,
                        1 => (n % 16) as u8,
                        2 => 15,
                        _ => u8::from(n % 50 == 49) * 9,
                    })
                    .collect();
                let lengths = (0..count as u32 * 3)
                    .map(|n| document_code(n, n % 5))
                    .collect();
                let mut writer = Writer::new(lengths);
                writer.push(&slots, &codes).unwrap();
                let mut at = 0;
                let out = writer.out.clone();
                let mut len = 0usize;
                loop {
                    let b = out[at];
                    len |= usize::from(b & 127) << (at * 7);
                    at += 1;
                    if b < 128 {
                        break;
                    }
                }
                assert_eq!(at + len, out.len());
                let mut got = Vec::new();
                read_record(&out[at..], count, &mut got).unwrap();
                assert_eq!(got, codes, "{count} {pattern}");
                for cut in 1..len {
                    assert!(read_record(&out[at..at + cut], count, &mut got).is_err());
                }
            }
        }
    }
}
