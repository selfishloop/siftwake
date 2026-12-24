//! Reads of a search by relevance: the words of a term, and one word's
//! documents with their counts a block at a time. Every slot handed out is
//! below the run's slot count, also from a damaged file with valid checksums.
use super::*;
use counts::{ENTRY, GROUP, MOST, Scores};

/// Documents of one block.
pub(crate) const LIST: usize = counts::BLOCK;
/// Bytes one read holds of a whole list.
const HELD: u64 = 1 << 20;
const LENGTHS_PAGE: usize = 1024;

/// Which words other than the term itself count for it, at a lower weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Parts {
    None,
    /// Words that start with the term.
    Start,
    /// Words that contain it.
    Inside,
}
impl Parts {
    /// Whether `word`, which is not `term`, counts for it.
    pub(crate) fn take(self, word: &str, term: &str) -> bool {
        match self {
            Self::None => false,
            Self::Start => word.starts_with(term),
            Self::Inside => word.contains(term),
        }
    }
}

/// One word's place in the dictionary.
#[derive(Clone, Copy)]
pub(crate) struct WordList {
    id: u32,
    /// No document scores the word higher.
    pub(crate) best: f32,
    span: (u64, u64),
}
impl WordList {
    /// Neighbours in the file have neighbouring places.
    pub(crate) fn place(&self) -> u32 {
        self.id
    }
    pub(crate) fn bytes(&self) -> u64 {
        self.span.1 - self.span.0
    }
    /// At most `LIST` documents: every one takes a byte.
    pub(crate) fn is_short(&self) -> bool {
        self.bytes() <= LIST as u64
    }
}
enum Ids {
    Range(std::ops::Range<u32>),
    /// Ascending; some may not contain the term.
    Listed(Vec<u32>),
}
/// A term in one dictionary.
pub(crate) struct TermWords {
    pub(crate) whole: Option<WordList>,
    /// Documents of the whole word.
    pub(crate) documents: u32,
    /// About the bytes of the other words' lists.
    pub(crate) part_bytes: u64,
    parts: Ids,
}
impl TermWords {
    /// Whether a document of the dictionary may have the term.
    pub(crate) fn any(&self) -> bool {
        self.whole.is_some() || self.part_bytes > 0
    }
    pub(crate) fn whole_bytes(&self) -> u64 {
        self.whole.map_or(0, |w| w.bytes())
    }
    fn part_count(&self) -> usize {
        match &self.parts {
            Ids::Range(r) => r.len(),
            Ids::Listed(ids) => ids.len(),
        }
    }
    fn part(&self, n: usize) -> u32 {
        match &self.parts {
            Ids::Range(r) => r.start + n as u32,
            Ids::Listed(ids) => ids[n],
        }
    }
}

fn corrupt() -> Error {
    Error::Corrupt("word dictionary counted list".into())
}
/// Slots of a list from its gaps, after slot `from`; the bytes read.
fn slots_of(gaps: &[u8], from: u32, out: &mut [u32]) -> Result<usize> {
    let mut slot = u64::from(from);
    let mut at = 0;
    for eight in out.chunks_mut(8) {
        if let (Ok(eight), Some(short)) = (
            <&mut [u32; 8]>::try_from(&mut *eight),
            gaps.get(at..).and_then(|g| g.first_chunk::<8>()),
        ) && u64::from_le_bytes(*short) & 0x8080_8080_8080_8080 == 0
        {
            for (out, &gap) in eight.iter_mut().zip(short) {
                slot += u64::from(gap);
                *out = slot as u32;
            }
            at += 8;
            continue;
        }
        for out in eight {
            let gap = varint(gaps, &mut at)?;
            slot = slot.checked_add(gap).ok_or_else(corrupt)?;
            *out = slot as u32;
        }
        if slot > u64::from(u32::MAX) {
            return Err(corrupt());
        }
    }
    // Slots only grow: the last one bounds them all.
    if slot > u64::from(u32::MAX) {
        return Err(corrupt());
    }
    Ok(at)
}

impl WordIndex {
    /// The words of `term`, which is letters and digits only.
    pub(crate) fn term_words(&self, term: &str, parts: Parts) -> Result<TermWords> {
        let mut decoded = Decoded::default();
        let range = self.prefix_range_in(term, &mut decoded)?;
        let mut found = TermWords {
            whole: None,
            documents: 0,
            part_bytes: 0,
            parts: Ids::Range(0..0),
        };
        let mut rest = range.clone();
        if !range.is_empty() {
            let span = self.posting_bounds(range.start, &mut decoded)?;
            let k = range.start - decoded.first;
            if decoded.word(k) == term.as_bytes() {
                let mut head = [0; 5];
                let len = (span.1 - span.0).min(5) as usize;
                self.read(HEADER + span.0, &mut head[..len])?;
                found.documents = varint(&head, &mut 0)? as u32;
                let mut best = [0];
                self.read(self.header.off_best + u64::from(range.start), &mut best)?;
                found.whole = Some(WordList {
                    id: range.start,
                    best: counts::bound(best[0]),
                    span,
                });
                rest.start += 1;
            }
            if parts == Parts::Start && !rest.is_empty() {
                let end = self.posting_bounds(rest.end - 1, &mut decoded)?.1;
                found.part_bytes = end - span.0 - found.whole_bytes();
                found.parts = Ids::Range(rest);
            }
        }
        if parts == Parts::Inside {
            let planned = if self.has_grams() {
                self.plan(term, u32::MAX)?
            } else {
                None
            };
            let mut ids = match planned {
                Some(ids) => ids,
                // No gram lists, or too broad a term for them.
                None => (self.scan_containing(term, u32::MAX)?).unwrap_or_default(),
            };
            if let Some(whole) = found.whole
                && let Ok(at) = ids.binary_search(&whole.id)
            {
                ids.remove(at);
            }
            // Not read for this: most words are in a few documents.
            found.part_bytes = ids.len() as u64 * 8;
            found.parts = Ids::Listed(ids);
        }
        Ok(found)
    }
    /// Reads what a search for the terms starts with, so that it waits for
    /// the disk now: the lengths, and the lists of the whole words.
    pub(crate) fn read_ahead(&self, terms: &[TermWords]) -> Result<()> {
        let mut piece = vec![0; 64 * 1024];
        let mut touch = |mut from: u64, to: u64| -> Result<()> {
            while from < to {
                let n = (to - from).min(piece.len() as u64);
                self.read(from, &mut piece[..n as usize])?;
                from += n;
            }
            Ok(())
        };
        let lengths = self.header.off_lengths;
        touch(lengths, lengths + self.header.binding.slots * 2)?;
        for term in terms {
            if let Some(whole) = &term.whole {
                let counts = self.count_record(whole.id)?;
                let from = HEADER + whole.span.0;
                touch(from, from + whole.bytes().min(HELD))?;
                touch(counts.0, counts.0 + (counts.1 - counts.0).min(HELD))?;
            }
            self.part_bests(term)?;
        }
        Ok(())
    }
    /// Best scores of the term's parts, as bytes for `counts::bound`.
    pub(crate) fn part_bests(&self, words: &TermWords) -> Result<Vec<u8>> {
        let count = words.part_count();
        if count == 0 {
            return Ok(Vec::new());
        }
        let first = words.part(0);
        let mut bests = vec![0; (words.part(count - 1) - first) as usize + 1];
        self.read(self.header.off_best + u64::from(first), &mut bests)?;
        if let Ids::Listed(ids) = &words.parts {
            for (n, id) in ids.iter().enumerate() {
                bests[n] = bests[(id - first) as usize];
            }
            bests.truncate(count);
        }
        Ok(bests)
    }
    /// The parts of `term` whose best score `keep` takes, best first.
    pub(crate) fn part_lists(
        &self,
        term: &str,
        words: &TermWords,
        bests: &[u8],
        keep: impl Fn(f32) -> bool,
    ) -> Result<Vec<WordList>> {
        let keep = |n: usize| keep(counts::bound(bests[n]));
        let block = |n: usize| words.part(n) / WORDS_PER_BLOCK;
        let mut out = Vec::new();
        let mut decoded = Decoded::default();
        let mut at = 0;
        while at < bests.len() {
            if !keep(at) {
                at += 1;
                continue;
            }
            // Neighbouring dictionary blocks are read together.
            let first = block(at);
            let (mut last, mut end) = (first, at + 1);
            while end < bests.len() {
                let block = block(end);
                if block > last + 1 || block - first >= RANGE_TOKENS / WORDS_PER_BLOCK {
                    break;
                }
                if keep(end) {
                    last = block;
                }
                end += 1;
            }
            while block(end - 1) > last {
                end -= 1;
            }
            self.decode(first..last + 1, None, &mut decoded)?;
            for n in (at..end).filter(|&n| keep(n)) {
                let id = words.part(n);
                let k = id - decoded.first;
                if matches!(words.parts, Ids::Listed(_))
                    && !word_matches(decoded.word(k), term, crate::Match::Substring)?
                {
                    continue;
                }
                out.push(WordList {
                    id,
                    best: counts::bound(bests[n]),
                    span: decoded.posting(k),
                });
            }
            at = end;
        }
        out.sort_unstable_by(|a, b| b.best.total_cmp(&a.best).then(b.bytes().cmp(&a.bytes())));
        Ok(out)
    }
    /// Start and end of the word's count record.
    fn count_record(&self, id: u32) -> Result<(u64, u64)> {
        let mut starts = [0; 8];
        let group = u64::from(id) / GROUP * 4;
        self.read(self.header.off_starts + group, &mut starts)?;
        let base = self.header.off_counts;
        let mut at = base + u64::from(u32_at(&starts, 0));
        let end = base + u64::from(u32_at(&starts, 4));
        if at > end || end > self.header.off_starts {
            return Err(corrupt());
        }
        let mut window: Vec<u8> = Vec::new();
        let mut start = 0;
        let mut skip = u64::from(id) % GROUP;
        loop {
            let need = 5.min(end - at);
            if window.is_empty() || at + need > start + window.len() as u64 {
                window.resize((end - at).min(256) as usize, 0);
                self.read(at, &mut window)?;
                start = at;
            }
            let mut p = (at - start) as usize;
            let from = p;
            let len = varint(&window, &mut p)?;
            at += (p - from) as u64;
            if len > end - at {
                return Err(corrupt());
            }
            if skip == 0 {
                return Ok((at, at + len));
            }
            skip -= 1;
            at += len;
        }
    }
    pub(crate) fn open_list(&self, list: &WordList) -> Result<Postings<'_>> {
        let counts = self.count_record(list.id)?;
        let mut head = [0; 5];
        let len = list.bytes().min(5) as usize;
        self.read(HEADER + list.span.0, &mut head[..len])?;
        let mut start = 0;
        let count = varint(&head, &mut start)?;
        // Every document takes a byte of the list.
        if count == 0 || count > list.bytes() || count > self.header.binding.slots {
            return Err(corrupt());
        }
        let mut out = Postings {
            index: self,
            count: count as usize,
            slots: (HEADER + list.span.0, HEADER + list.span.1),
            counts,
            blocks: Vec::new(),
            slot_bytes: Vec::new(),
            count_bytes: Vec::new(),
            held: false,
        };
        if out.count <= LIST {
            out.blocks.push(Block {
                last: self.header.binding.slots as u32 - 1,
                slots: start as u32,
                counts: 0,
                best: list.best,
            });
            return Ok(out);
        }
        let blocks = out.count.div_ceil(LIST);
        let mut table = vec![0; blocks * ENTRY];
        if table.len() as u64 > counts.1 - counts.0 {
            return Err(corrupt());
        }
        self.read(counts.0, &mut table)?;
        out.counts.0 += table.len() as u64;
        out.blocks.reserve_exact(blocks);
        for entry in table.as_chunks::<ENTRY>().0 {
            let block = Block {
                last: u32_at(entry, 0),
                slots: u32_at(entry, 4),
                counts: u32_at(entry, 8),
                best: f32::from_bits(u32_at(entry, 12)),
            };
            let after = out.blocks.last().is_none_or(|b| {
                b.last < block.last && b.slots < block.slots && b.counts < block.counts
            });
            if !after
                || u64::from(block.last) >= self.header.binding.slots
                || u64::from(block.slots) >= list.bytes()
                || u64::from(block.counts) >= out.counts.1 - out.counts.0
                || !(0.0..=MOST).contains(&block.best)
            {
                return Err(corrupt());
            }
            out.blocks.push(block);
        }
        Ok(out)
    }
    pub(crate) fn document_lengths(&self) -> Lengths<'_> {
        let slots = self.header.binding.slots as usize;
        Lengths {
            index: self,
            codes: vec![0; slots],
            pages: vec![false; slots.div_ceil(LENGTHS_PAGE)],
            failed: None,
        }
    }
}

#[derive(Clone, Copy)]
struct Block {
    last: u32,
    /// Starts in the slot list and in the codes.
    slots: u32,
    counts: u32,
    best: f32,
}
/// One word's documents, read a block at a time.
pub(crate) struct Postings<'a> {
    index: &'a WordIndex,
    count: usize,
    /// Start and end in the file.
    slots: (u64, u64),
    counts: (u64, u64),
    blocks: Vec<Block>,
    slot_bytes: Vec<u8>,
    count_bytes: Vec<u8>,
    /// The two hold the whole list.
    held: bool,
}
impl Postings<'_> {
    pub(crate) fn blocks(&self) -> usize {
        self.blocks.len()
    }
    /// No document of block `b` scores higher.
    pub(crate) fn best(&self, b: usize) -> f32 {
        self.blocks[b].best
    }
    pub(crate) fn last(&self, b: usize) -> u32 {
        self.blocks[b].last
    }
    /// The lowest slot block `b` may hold.
    pub(crate) fn from(&self, b: usize) -> u32 {
        if b == 0 {
            0
        } else {
            self.blocks[b - 1].last + 1
        }
    }
    /// The block that may hold `slot`; `blocks()` after the last.
    pub(crate) fn at(&self, slot: u32) -> usize {
        self.blocks.partition_point(|b| b.last < slot)
    }
    /// About `blocks` will be read: a good part of a list is cheaper to read
    /// at once.
    pub(crate) fn hold(&mut self, blocks: usize) -> Result<()> {
        let (slots, counts) = (self.slots.1 - self.slots.0, self.counts.1 - self.counts.0);
        if self.held || blocks < 2 || blocks < self.blocks.len() / 16 || slots + counts > HELD {
            return Ok(());
        }
        self.slot_bytes.resize(slots as usize, 0);
        self.index.read(self.slots.0, &mut self.slot_bytes)?;
        self.count_bytes.resize(counts as usize, 0);
        self.index.read(self.counts.0, &mut self.count_bytes)?;
        self.held = true;
        Ok(())
    }
    /// Every document of block `b`, in slot order, with its count code.
    #[inline(always)]
    pub(crate) fn block(&mut self, b: usize, mut each: impl FnMut(u32, u8)) -> Result<()> {
        let (mut slots, mut codes) = ([0u32; LIST], [0u8; LIST]);
        let n = self.decode(b, &mut slots, &mut codes)?;
        for (&slot, &code) in slots[..n].iter().zip(&codes[..n]) {
            each(slot, code);
        }
        Ok(())
    }
    fn decode(
        &mut self,
        b: usize,
        slots: &mut [u32; LIST],
        codes: &mut [u8; LIST],
    ) -> Result<usize> {
        let block = self.blocks[b];
        let next = self.blocks.get(b + 1);
        let (slots_end, counts_end) = (self.slots.1 - self.slots.0, self.counts.1 - self.counts.0);
        let mut list = u64::from(block.slots)..next.map_or(slots_end, |n| u64::from(n.slots));
        let mut counts = u64::from(block.counts)..next.map_or(counts_end, |n| u64::from(n.counts));
        if !self.held {
            self.slot_bytes.resize((list.end - list.start) as usize, 0);
            let at = self.slots.0 + list.start;
            self.index.read(at, &mut self.slot_bytes)?;
            self.count_bytes
                .resize((counts.end - counts.start) as usize, 0);
            let at = self.counts.0 + counts.start;
            self.index.read(at, &mut self.count_bytes)?;
            list = 0..list.end - list.start;
            counts = 0..counts.end - counts.start;
        }
        let list = &self.slot_bytes[list.start as usize..list.end as usize];
        let counts = &self.count_bytes[counts.start as usize..counts.end as usize];
        let n = (self.count - b * LIST).min(LIST);
        let from = if b == 0 { 0 } else { self.blocks[b - 1].last };
        let read = slots_of(list, from, &mut slots[..n])?;
        let last = slots[n - 1];
        let as_listed = if self.blocks.len() > 1 {
            last == block.last
        } else {
            last <= block.last
        };
        if read != list.len() || !as_listed {
            return Err(corrupt());
        }
        if counts.is_empty() && self.blocks.len() == 1 {
            codes[..n].fill(0);
        } else if counts::read_codes(counts, &mut codes[..n])? != counts.len() {
            return Err(corrupt());
        }
        Ok(n)
    }
}

/// File bytes read ahead: lists of neighbouring words lie side by side.
#[derive(Default)]
struct Ahead {
    start: u64,
    bytes: Vec<u8>,
}
impl Ahead {
    /// `len` bytes at `at`, within a section that ends at `end`.
    fn get(&mut self, index: &WordIndex, at: u64, len: u64, end: u64) -> Result<&[u8]> {
        if at.checked_add(len).is_none_or(|e| e > end) {
            return Err(corrupt());
        }
        if at < self.start || at + len > self.start + self.bytes.len() as u64 {
            self.bytes.resize((end - at).min(len.max(8192)) as usize, 0);
            index.read(at, &mut self.bytes)?;
            self.start = at;
        }
        let at = (at - self.start) as usize;
        Ok(&self.bytes[at..at + len as usize])
    }
}
/// Reads short lists in word order with few file reads.
#[derive(Default)]
pub(crate) struct ShortLists {
    slots: Ahead,
    counts: Ahead,
    starts: Ahead,
    /// The word after the last one whose counts were read, and their start.
    next: Option<(u32, u64)>,
}
impl ShortLists {
    /// The documents of `list` that `keep` takes, with their count codes. The
    /// counts are read only when there is one.
    pub(crate) fn read(
        &mut self,
        index: &WordIndex,
        list: &WordList,
        keep: impl Fn(u32) -> bool,
        mut each: impl FnMut(u32, u8),
    ) -> Result<()> {
        let h = &index.header;
        let at = HEADER + list.span.0;
        let bytes = self.slots.get(index, at, list.bytes(), h.off_text)?;
        let mut start = 0;
        let n = varint(bytes, &mut start)? as usize;
        let mut slots = [0u32; LIST];
        if n == 0 || n > LIST {
            return Err(corrupt());
        }
        let read = slots_of(&bytes[start..], 0, &mut slots[..n])?;
        if start + read != bytes.len() || u64::from(slots[n - 1]) >= h.binding.slots {
            return Err(corrupt());
        }
        if !slots[..n].iter().any(|&s| keep(s)) {
            return Ok(());
        }
        let group = u64::from(list.id) / GROUP;
        let (mut at, mut skip) = match self.next {
            Some((next, at)) if next <= list.id && u64::from(next) / GROUP == group => {
                (at, list.id - next)
            }
            _ => {
                let b = self
                    .starts
                    .get(index, h.off_starts + group * 4, 4, h.off_best)?;
                let start = h.off_counts + u64::from(u32_at(b, 0));
                (start, list.id % GROUP as u32)
            }
        };
        let len = loop {
            let left = h.off_starts.checked_sub(at).ok_or_else(corrupt)?;
            let b = self.counts.get(index, at, left.min(5), h.off_starts)?;
            let mut p = 0;
            let len = varint(b, &mut p)?;
            at += p as u64;
            if skip == 0 {
                break len;
            }
            skip -= 1;
            at = at.checked_add(len).ok_or_else(corrupt)?;
        };
        let data = self.counts.get(index, at, len, h.off_starts)?;
        self.next = Some((list.id + 1, at + len));
        let mut codes = [0u8; LIST];
        if !data.is_empty() && counts::read_codes(data, &mut codes[..n])? != data.len() {
            return Err(corrupt());
        }
        for (&slot, &code) in slots[..n].iter().zip(&codes[..n]) {
            if keep(slot) {
                each(slot, code);
            }
        }
        Ok(())
    }
}

/// Length codes of the run's documents, read a page at a time when asked for.
pub(crate) struct Lengths<'a> {
    index: &'a WordIndex,
    codes: Vec<u16>,
    pages: Vec<bool>,
    failed: Option<Error>,
}
impl Lengths<'_> {
    pub(crate) fn len(&self) -> usize {
        self.codes.len()
    }
    /// 0 after a failed read, which `check` then reports.
    #[inline(always)]
    pub(crate) fn of(&mut self, slot: u32) -> u16 {
        if !self.pages[slot as usize / LENGTHS_PAGE] {
            self.page(slot as usize / LENGTHS_PAGE);
        }
        self.codes[slot as usize]
    }
    pub(crate) fn check(&mut self) -> Result<()> {
        self.failed.take().map_or(Ok(()), Err)
    }
    #[cold]
    fn page(&mut self, page: usize) {
        self.pages[page] = true;
        let from = page * LENGTHS_PAGE;
        let to = (from + LENGTHS_PAGE).min(self.codes.len());
        let mut bytes = [0; LENGTHS_PAGE * 2];
        let bytes = &mut bytes[..(to - from) * 2];
        let at = self.index.header.off_lengths + from as u64 * 2;
        if let Err(e) = self.index.read(at, bytes) {
            self.failed.get_or_insert(e);
            return;
        }
        for (code, b) in self.codes[from..to]
            .iter_mut()
            .zip(bytes.as_chunks::<2>().0)
        {
            *code = u16::from_le_bytes(*b);
        }
    }
}

/// How a document answers a term: the score of the whole word, and the best
/// of its parts. 0 without one.
pub(crate) type TermScore = (f32, f32);
/// The scores the lists would give a document, from its folded title and text.
pub(crate) fn document_scores(title: &str, text: &str, terms: &[(&str, Parts)]) -> Vec<TermScore> {
    let (mut all, mut in_title) = (0u32, 0u32);
    let mut found: HashMap<&str, u32> = HashMap::new();
    let title_words = words_of(title).map(|w| (w, counts::IN_TITLE | 1));
    for (word, add) in title_words.chain(words_of(text).map(|w| (w, 1))) {
        all = all.saturating_add(1);
        in_title += u32::from(add != 1);
        if terms
            .iter()
            .any(|(t, parts)| word == *t || parts.take(word, t))
        {
            let count = found.entry(word).or_default();
            *count = counts::add(*count, add);
        }
    }
    let document = counts::document_code(all, in_title);
    let scores = Scores::new();
    let score = |term: &(&str, Parts)| {
        let mut best = (0f32, 0f32);
        for (word, &count) in &found {
            let s = scores.of(document, counts::code(count));
            if *word == term.0 {
                best.0 = s;
            } else if term.1.take(word, term.0) {
                best.1 = best.1.max(s);
            }
        }
        best
    };
    terms.iter().map(score).collect()
}
