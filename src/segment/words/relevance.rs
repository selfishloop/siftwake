//! Reads of a search by relevance: the words of a term, and one word's
//! documents with their counts a block at a time. Every slot handed out is
//! below the run's slot count, also from a damaged file with valid checksums.
use super::*;
use counts::{Codes, ENTRY, GROUP, MOST, Scores};

/// Documents of one block.
pub(crate) const LIST: usize = counts::BLOCK;
/// Bytes one read holds of a whole list.
const HELD: u64 = 1 << 20;
/// Bytes that take about as long to copy as one more read takes: a system
/// call where files are not mapped.
const READ_COST: u64 = 4096;
const LENGTHS_PAGE: usize = 1024;
/// Most slots whose lengths stay in memory: 2 MiB for one dictionary.
const LENGTHS_KEPT: usize = 1 << 20;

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
    pub(crate) fn bytes(&self) -> u64 {
        self.span.1 - self.span.0
    }
    /// At most `LIST` documents: a list of more takes more bytes.
    pub(crate) fn is_short(&self) -> bool {
        self.bytes() <= LIST as u64
    }
}
enum Ids {
    Range(std::ops::Range<u32>),
    /// Ascending; some may not contain the term when the flag is not set.
    Listed(Vec<u32>, bool),
    /// Words that contain the term, not looked up yet.
    Unread,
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
        self.whole.is_some() || self.part_bytes > 0 || self.is_unread()
    }
    /// Whether `read_inside` is still to do before the parts are used.
    pub(crate) fn is_unread(&self) -> bool {
        matches!(self.parts, Ids::Unread)
    }
    pub(crate) fn set_inside(&mut self, (ids, certain): (Vec<u32>, bool)) {
        // Not read for this: most words are in a few documents.
        self.part_bytes = ids.len() as u64 * 8;
        self.parts = Ids::Listed(ids, certain);
    }
    pub(crate) fn whole_bytes(&self) -> u64 {
        self.whole.map_or(0, |w| w.bytes())
    }
    fn part_count(&self) -> usize {
        match &self.parts {
            Ids::Range(r) => r.len(),
            Ids::Listed(ids, _) => ids.len(),
            Ids::Unread => 0,
        }
    }
    fn part(&self, n: usize) -> u32 {
        match &self.parts {
            Ids::Range(r) => r.start + n as u32,
            Ids::Listed(ids, _) => ids[n],
            Ids::Unread => 0,
        }
    }
}

fn corrupt() -> Error {
    Error::Corrupt("word dictionary counted list".into())
}
impl WordIndex {
    /// The words of `term`, which is letters and digits only; those that only
    /// contain it are left to `read_inside`. `decoded`: room to work in.
    pub(crate) fn term_words(
        &self,
        term: &str,
        parts: Parts,
        decoded: &mut Decoded,
    ) -> Result<TermWords> {
        let range = if parts == Parts::Start {
            self.prefix_range_in(term, decoded)?
        } else {
            self.exact_word_in(term, decoded)?
        };
        let mut found = TermWords {
            whole: None,
            documents: 0,
            part_bytes: 0,
            parts: Ids::Range(0..0),
        };
        let mut rest = range.clone();
        if !range.is_empty() {
            let span = self.posting_bounds(range.start, decoded)?;
            let k = range.start - decoded.first;
            if decoded.word(k) == term.as_bytes() {
                let mut head = [0; 5];
                let bytes = span.1 - span.0;
                let len = bytes.min(5) as usize;
                self.read(HEADER + span.0, &mut head[..len])?;
                found.documents = slot_lists::count(&head[..len], bytes)?.0 as u32;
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
                let end = self.posting_bounds(rest.end - 1, decoded)?.1;
                found.part_bytes = end - span.0 - found.whole_bytes();
                found.parts = Ids::Range(rest);
            }
        }
        if parts == Parts::Inside {
            found.parts = Ids::Unread;
        }
        Ok(found)
    }
    /// The words that contain `term`, for `set_inside`. One of a single
    /// character takes a pass over the whole dictionary.
    pub(crate) fn read_inside(&self, term: &str, found: &TermWords) -> Result<(Vec<u32>, bool)> {
        let planned = if self.has_grams() {
            self.plan(term, u32::MAX)?
        } else {
            None
        };
        let mut ids = match planned {
            Some(ids) => ids,
            // No gram lists, or too broad a term for them.
            None => (self.containing(term, u32::MAX)?).unwrap_or_default(),
        };
        if let Some(whole) = found.whole
            && let Ok(at) = ids.binary_search(&whole.id)
        {
            ids.remove(at);
        }
        // Up to three characters are one gram or less: its list names the
        // words that have it. Those with all grams of a longer term may not.
        Ok((ids, term.chars().nth(3).is_none()))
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
        if self.lengths.get().is_none() {
            touch(lengths, lengths + self.header.binding.slots * 2)?;
        }
        for term in terms {
            if let Some(whole) = &term.whole {
                let (counts, _) = self.count_record(whole.id)?;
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
        debug_assert!(!words.is_unread());
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut bests = vec![0; count];
        let ids = match &words.parts {
            Ids::Range(ids) => {
                self.read(self.header.off_best + u64::from(ids.start), &mut bests)?;
                return Ok(bests);
            }
            Ids::Listed(ids, _) => ids,
            Ids::Unread => return Err(corrupt()),
        };
        // Near ones are read together, without what lies between the others.
        let mut near = Vec::new();
        let mut at = 0;
        while at < ids.len() {
            let first = ids[at];
            let mut end = at + 1;
            while end < ids.len()
                && u64::from(ids[end] - ids[end - 1]) <= READ_COST
                && u64::from(ids[end] - first) < 4 * READ_COST
            {
                end += 1;
            }
            near.clear();
            near.resize((ids[end - 1] - first) as usize + 1, 0);
            self.read(self.header.off_best + u64::from(first), &mut near)?;
            for n in at..end {
                bests[n] = near[(ids[n] - first) as usize];
            }
            at = end;
        }
        Ok(bests)
    }
    /// The parts of `term` whose best score `keep` takes, in word order.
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
            let listed = matches!(words.parts, Ids::Listed(_, false));
            if listed {
                self.decode(first..last + 1, None, &mut decoded)?;
            } else {
                self.decode_postings(first..last + 1, &mut decoded)?;
            }
            for n in (at..end).filter(|&n| keep(n)) {
                let id = words.part(n);
                let k = id - decoded.first;
                if listed && !word_matches(decoded.word(k), term, crate::Match::Substring)? {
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
        Ok(out)
    }
    /// Start and end of the word's count record, and the bytes read around
    /// its start.
    fn count_record(&self, id: u32) -> Result<((u64, u64), Ahead)> {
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
                return Ok((
                    (at, at + len),
                    Ahead {
                        start,
                        bytes: window,
                    },
                ));
            }
            skip -= 1;
            at += len;
        }
    }
    pub(crate) fn open_list(&self, list: &WordList) -> Result<Postings<'_>> {
        let (counts, mut near) = self.count_record(list.id)?;
        // A short list is read whole at once.
        let short = list.bytes() <= READ_COST && counts.1 - counts.0 <= READ_COST;
        let len = if short {
            list.bytes()
        } else {
            list.bytes().min(5)
        };
        let mut slot_bytes = vec![0; len as usize];
        self.read(HEADER + list.span.0, &mut slot_bytes)?;
        let (count, start) = slot_lists::count(&slot_bytes, list.bytes())?;
        if count as u64 > self.header.binding.slots {
            return Err(corrupt());
        }
        let mut out = Postings {
            index: self,
            count,
            slots: (HEADER + list.span.0, HEADER + list.span.1),
            counts,
            blocks: Vec::new(),
            slot_bytes,
            count_bytes: Vec::new(),
            held: short,
            single: 0,
        };
        if out.count <= LIST {
            out.blocks.push(Block {
                last: self.header.binding.slots as u32 - 1,
                slots: start as u32,
                counts: 0,
                best: list.best,
            });
            if short {
                let bytes = near.get(self, counts.0, counts.1 - counts.0, counts.1)?;
                out.count_bytes.extend_from_slice(bytes);
            }
            return Ok(out);
        }
        let blocks = out.count.div_ceil(LIST);
        let mut table = vec![0; blocks * ENTRY];
        if table.len() as u64 > counts.1 - counts.0 {
            return Err(corrupt());
        }
        if short {
            let bytes = near.get(self, counts.0, counts.1 - counts.0, counts.1)?;
            let (head, codes) = bytes.split_at(table.len());
            table.copy_from_slice(head);
            out.count_bytes.extend_from_slice(codes);
        } else {
            self.read(counts.0, &mut table)?;
        }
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
            kept: self.lengths.get().map(|all| &**all),
            slots,
            codes: Vec::new(),
            pages: Vec::new(),
            single: 0,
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
    /// Blocks read one by one.
    single: u64,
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
        if self.held || blocks < 2 || !self.worth(blocks as u64) {
            return Ok(());
        }
        let (slots, counts) = (self.slots.1 - self.slots.0, self.counts.1 - self.counts.0);
        self.slot_bytes.resize(slots as usize, 0);
        self.index.read(self.slots.0, &mut self.slot_bytes)?;
        self.count_bytes.resize(counts as usize, 0);
        self.index.read(self.counts.0, &mut self.count_bytes)?;
        self.held = true;
        Ok(())
    }
    /// Whether `blocks` read one by one cost as much as the whole list.
    fn worth(&self, blocks: u64) -> bool {
        let bytes = self.slots.1 - self.slots.0 + self.counts.1 - self.counts.0;
        bytes <= HELD.min(blocks * 2 * READ_COST)
    }
    /// Every document of block `b`, in slot order, with its count code.
    #[inline(always)]
    pub(crate) fn block(&mut self, b: usize, mut each: impl FnMut(u32, u8)) -> Result<()> {
        let (mut slots, mut all) = ([0u32; LIST], [0u8; LIST]);
        let (list, codes) = self.load(b)?;
        let n = self.slots(b, list, &mut slots)?;
        self.codes(codes, n)?.all(&mut all);
        for (&slot, &code) in slots[..n].iter().zip(&all[..n]) {
            each(slot, code);
        }
        Ok(())
    }
    /// The documents of block `b` that `keep` takes, with their count codes.
    #[inline(always)]
    pub(crate) fn block_of(
        &mut self,
        b: usize,
        mut keep: impl FnMut(u32) -> bool,
        mut each: impl FnMut(u32, u8),
    ) -> Result<()> {
        let mut slots = [0u32; LIST];
        let (list, codes) = self.load(b)?;
        let n = self.slots(b, list, &mut slots)?;
        let codes = self.codes(codes, n)?;
        for (at, &slot) in slots[..n].iter().enumerate() {
            if keep(slot) {
                each(slot, codes.at(at));
            }
        }
        Ok(())
    }
    /// Which of `wanted`, in slot order, block `b` has: their places there,
    /// with the count codes.
    pub(crate) fn meet(
        &mut self,
        b: usize,
        wanted: &[(u32, i32)],
        found: &mut Vec<(u32, u8)>,
    ) -> Result<()> {
        found.clear();
        let (list, codes) = self.load(b)?;
        let n = self.documents(b);
        let last = self.blocks[b].last;
        let set = if self.blocks.len() > 1 {
            slot_lists::Set::new(
                &self.slot_bytes[list.clone()],
                self.count,
                self.from(b),
                n,
                last,
            )?
        } else {
            None
        };
        if let Some(set) = set {
            let codes = self.codes(codes, n)?;
            for (i, &(slot, _)) in (0..).zip(wanted) {
                if let Some(at) = set.place(slot) {
                    found.push((i, codes.at(at)));
                }
            }
            return Ok(());
        }
        let mut slots = [0u32; LIST];
        self.slots(b, list, &mut slots)?;
        let codes = self.codes(codes, n)?;
        let slots = &slots[..n];
        let few = wanted.len() < 16;
        let mut at = 0;
        for (i, &(slot, _)) in (0..).zip(wanted) {
            if few {
                at += slots[at..].partition_point(|&s| s < slot);
            } else {
                while at < n && slots[at] < slot {
                    at += 1;
                }
            }
            if at == n {
                break;
            }
            if slots[at] == slot {
                found.push((i, codes.at(at)));
            }
        }
        Ok(())
    }
    /// Documents of block `b`.
    fn documents(&self, b: usize) -> usize {
        (self.count - b * LIST).min(LIST)
    }
    /// Where the slots and the codes of block `b` are in the bytes held.
    fn load(&mut self, b: usize) -> Result<(Range, Range)> {
        // Which blocks a search needs shows only as it goes. Once those read
        // cost as much as the whole list, it is read: at most twice the cost
        // of the better way.
        if !self.held && self.blocks.len() > 1 {
            self.single += 1;
            if self.worth(self.single) {
                self.hold(self.blocks.len())?;
            }
        }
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
        Ok((
            list.start as usize..list.end as usize,
            counts.start as usize..counts.end as usize,
        ))
    }
    /// The slots of block `b` from its bytes; how many.
    fn slots(&self, b: usize, list: Range, slots: &mut [u32; LIST]) -> Result<usize> {
        let (list, block) = (&self.slot_bytes[list], self.blocks[b]);
        let n = self.documents(b);
        let read = slot_lists::read_block(list, self.count, self.from(b), &mut slots[..n])?;
        let last = slots[n - 1];
        let as_listed = if self.blocks.len() > 1 {
            last == block.last
        } else {
            last <= block.last
        };
        if read != list.len() || !as_listed {
            return Err(corrupt());
        }
        Ok(n)
    }
    /// The codes of a block of `n` documents.
    fn codes(&self, codes: Range, n: usize) -> Result<Codes<'_>> {
        if codes.is_empty() && self.blocks.len() == 1 {
            return Ok(Codes::once());
        }
        Codes::new(&self.count_bytes[codes], n)
    }
}
type Range = std::ops::Range<usize>;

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
            // More each time while the reads go on nearby.
            let had = self.bytes.len() as u64;
            let near = at >= self.start && at - self.start <= 2 * had;
            let ahead = if near { (4 * had).min(8192) } else { 512 };
            self.bytes
                .resize((end - at).min(len.max(ahead)) as usize, 0);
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
        let (n, start) = slot_lists::count(bytes, list.bytes())?;
        let mut one = [0u32; 1];
        let mut more;
        // Most words are in one document.
        let slots = match n {
            1 => &mut one[..],
            2..=LIST => {
                more = [0u32; LIST];
                &mut more[..n]
            }
            _ => return Err(corrupt()),
        };
        let read = slot_lists::read_block(&bytes[start..], n, 0, slots)?;
        if start + read != bytes.len() || u64::from(slots[n - 1]) >= h.binding.slots {
            return Err(corrupt());
        }
        if !slots.iter().any(|&s| keep(s)) {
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
        for (&slot, &code) in slots.iter().zip(&codes) {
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
    /// All of them, when the dictionary has them in memory.
    kept: Option<&'a [u16]>,
    slots: usize,
    codes: Vec<u16>,
    pages: Vec<bool>,
    /// Pages read one by one.
    single: u64,
    failed: Option<Error>,
}
impl Lengths<'_> {
    pub(crate) fn len(&self) -> usize {
        self.slots
    }
    /// 0 after a failed read, which `check` then reports.
    #[inline(always)]
    pub(crate) fn of(&mut self, slot: u32) -> u16 {
        if let Some(kept) = self.kept {
            return kept[slot as usize];
        }
        let slot = slot as usize;
        if self.pages.get(slot / LENGTHS_PAGE) == Some(&true) {
            return self.codes[slot];
        }
        self.page(slot)
    }
    pub(crate) fn check(&mut self) -> Result<()> {
        self.failed.take().map_or(Ok(()), Err)
    }
    #[cold]
    fn page(&mut self, slot: usize) -> u16 {
        let page = slot / LENGTHS_PAGE;
        self.codes.resize(self.slots, 0);
        self.pages.resize(self.slots.div_ceil(LENGTHS_PAGE), false);
        // As for a list: all of them once the pages read cost as much.
        self.single += 1;
        let all = self.slots as u64 * 2 <= self.single * 2 * READ_COST;
        let pages = if all {
            0..self.pages.len()
        } else {
            page..page + 1
        };
        let from = pages.start * LENGTHS_PAGE;
        let to = (pages.end * LENGTHS_PAGE).min(self.slots);
        self.pages[pages].fill(true);
        if let Err(e) = self.read(from, to) {
            self.failed.get_or_insert(e);
        } else if all && self.slots <= LENGTHS_KEPT {
            let codes = std::mem::take(&mut self.codes);
            self.kept = Some(self.index.lengths.get_or_init(|| codes.into()));
            return self.of(slot as u32);
        }
        self.codes[slot]
    }
    fn read(&mut self, from: usize, to: usize) -> Result<()> {
        let mut bytes = [0; LENGTHS_PAGE * 2 * 8];
        let mut at = self.index.header.off_lengths + from as u64 * 2;
        for codes in self.codes[from..to].chunks_mut(LENGTHS_PAGE * 8) {
            let bytes = &mut bytes[..codes.len() * 2];
            self.index.read(at, bytes)?;
            for (code, b) in codes.iter_mut().zip(bytes.as_chunks::<2>().0) {
                *code = u16::from_le_bytes(*b);
            }
            at += bytes.len() as u64;
        }
        Ok(())
    }
}

/// Calls `each` with the words of a folded text that count for a term. The
/// words between them are only looked at where the term's first letters are.
fn words_with<'t>(text: &'t str, (term, parts): (&str, Parts), mut each: impl FnMut(&'t str)) {
    let (bytes, wanted) = (text.as_bytes(), term.as_bytes());
    let Some(&first) = wanted.first() else {
        return;
    };
    const ONES: u64 = 0x0101_0101_0101_0101;
    let second = wanted.get(1).copied();
    let mut done = 0;
    let mut look = |at: usize| {
        if at < done || !bytes[at..].starts_with(wanted) {
            return;
        }
        let before = text[..at].chars().rev();
        let start = at
            - before
                .take_while(|c| c.is_alphanumeric())
                .map(char::len_utf8)
                .sum::<usize>();
        if start != at && parts != Parts::Inside {
            return;
        }
        let rest = &text[at..];
        let end = at
            + rest
                .find(|c: char| !c.is_alphanumeric())
                .unwrap_or(rest.len());
        let word = &text[start..end];
        if word == term || parts.take(word, term) {
            done = end;
            each(word);
        }
    };
    // Eight places at a time: those that may have the first two bytes.
    let mut at = 0;
    while let Some(eight) = bytes.get(at..).and_then(|b| b.first_chunk::<8>()) {
        let mut other = u64::from_le_bytes(*eight) ^ (ONES * u64::from(first));
        if let (Some(second), Some(next)) = (second, bytes[at + 1..].first_chunk::<8>()) {
            other |= u64::from_le_bytes(*next) ^ (ONES * u64::from(second));
        }
        let mut found = other.wrapping_sub(ONES) & !other & ONES << 7;
        while found != 0 {
            look(at + found.trailing_zeros() as usize / 8);
            found &= found - 1;
        }
        at += 8;
    }
    (at..bytes.len()).for_each(look);
}
/// `document_scores` of a document whose length code is known.
pub(crate) fn text_scores(
    document: u16,
    title: &str,
    text: &str,
    terms: &[(&str, Parts)],
) -> Vec<TermScore> {
    let scores = Scores::new();
    let mut found: HashMap<&str, u32> = HashMap::new();
    let score = |term: &(&str, Parts)| {
        found.clear();
        for (part, add) in [(title, counts::IN_TITLE | 1), (text, 1)] {
            words_with(part, *term, |word| {
                let count = found.entry(word).or_default();
                *count = counts::add(*count, add);
            });
        }
        let mut best = (0f32, 0f32);
        for (word, &count) in &found {
            let s = scores.of(document, counts::code(count));
            if *word == term.0 {
                best.0 = s;
            } else {
                best.1 = best.1.max(s);
            }
        }
        best
    };
    terms.iter().map(score).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_with_and_without_reading_every_word_are_equal() {
        let pieces = [
            "bir", "bi", "b", "r", "i", "ş", "birbir", "ğ", "x", "7", " ", " ", " ", "-", ".",
            "\n", "é", "日本", "ka", "a", "k", "ibir",
        ];
        let names = [
            "b",
            "bi",
            "bir",
            "ka",
            "k",
            "ş",
            "é",
            "日",
            "birbirbir",
            "r7",
        ];
        let mut seed = 5u64;
        let mut next = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 33) as usize % below
        };
        let mut hits = 0;
        for _ in 0..3_000 {
            let mut some = |most: usize| -> String {
                (0..next(most))
                    .map(|_| pieces[next(pieces.len())])
                    .collect()
            };
            let (title, text) = (some(8), some(120));
            let words = |t| words_of(t).count() as u32;
            let document = counts::document_code(words(&title) + words(&text), words(&title));
            for parts in [Parts::None, Parts::Start, Parts::Inside] {
                let terms: Vec<_> = names.iter().map(|&n| (n, parts)).collect();
                let want = document_scores(&title, &text, &terms);
                hits += want.iter().filter(|s| s.0 + s.1 > 0.0).count();
                let got = text_scores(document, &title, &text, &terms);
                assert_eq!(got, want, "{title:?} {text:?} {parts:?}");
            }
        }
        assert!(hits > 10_000);
    }
}
