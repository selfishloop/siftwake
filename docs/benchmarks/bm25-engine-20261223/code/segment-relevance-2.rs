// Trial: reads of the counts section. Included by words.rs.
impl Records<'_> {
    pub(crate) fn lengths(&self) -> Result<Vec<u16>> {
        self.index.lengths()
    }
    pub(crate) fn next_counted(&mut self) -> Result<Option<(&[u8], &[u32], &[u8])>> {
        if self.next()?.is_none() {
            return Ok(None);
        }
        let end = self.index.header.off_index - self.index.header.off_gram_postings;
        let fill = |me: &mut Self, need: u64| -> Result<()> {
            if me.count_at < me.count_start
                || me.count_at + need > me.count_start + me.count_window.len() as u64
            {
                let len = (end - me.count_at).min(need.max(RECORDS_WINDOW));
                me.count_window.resize(len as usize, 0);
                let at = me.index.header.off_gram_postings + me.count_at;
                me.index.read(at, &mut me.count_window)?;
                me.count_start = me.count_at;
            }
            Ok(())
        };
        fill(self, 5.min(end - self.count_at))?;
        let mut at = (self.count_at - self.count_start) as usize;
        let from = at;
        let len = varint(&self.count_window, &mut at)?;
        self.count_at += (at - from) as u64;
        fill(self, len)?;
        let at = (self.count_at - self.count_start) as usize;
        let data = &self.count_window[at..at + len as usize];
        self.codes.clear();
        let n = self.slots.len();
        let mut p = if n > 128 { n.div_ceil(128) * super::counts::ENTRY } else { 0 };
        if data.is_empty() {
            self.codes.resize(n, 0);
        } else {
            let mut left = n;
            while left > 0 {
                let m = left.min(128);
                p += codes(&data[p..], m, |q| self.codes.push(q));
                left -= m;
            }
        }
        self.count_at += len;
        let k = self.next - 1 - self.decoded.first;
        Ok(Some((self.decoded.word(k), &self.slots, &self.codes)))
    }
}

/// Codes of one block of `n`; returns the bytes read.
#[inline(always)]
fn codes(data: &[u8], n: usize, mut f: impl FnMut(u8)) -> usize {
    let at = n.div_ceil(8);
    let mut k = 0;
    for i in 0..n {
        f(if data[i / 8] >> (i % 8) & 1 == 1 {
            let q = data[at + k / 2] >> (k % 2 * 4) & 15;
            k += 1;
            q
        } else {
            0
        });
    }
    at + k.div_ceil(2)
}

/// One word's list, its blocks read on demand.
pub(crate) struct Scored<'a> {
    index: &'a WordIndex,
    pub(crate) n: u32,
    pub(crate) max: f32,
    slots: u64,
    slots_end: u64,
    counts: u64,
    counts_end: u64,
    /// (last slot, slot-list start, counts start, best score)
    table: Vec<(u32, u32, u32, f32)>,
    buffer: Vec<u8>,
    codes: Vec<u8>,
}
/// A term in one dictionary.
pub(crate) struct Found {
    pub(crate) range: std::ops::Range<u32>,
    pub(crate) exact: Option<(u32, (u64, u64))>,
    pub(crate) documents: u32,
    /// Bytes of all lists of the range.
    pub(crate) bytes: u64,
}
impl WordIndex {
    pub(crate) fn counted(&self) -> bool {
        self.header.off_index != 0
    }
    fn maxima_at(&self) -> u64 {
        self.header.off_index + (self.header.tokens.div_ceil(16) + 1) * 4
    }
    pub(crate) fn lengths(&self) -> Result<Vec<u16>> {
        let mut out = vec![0; self.header.binding.slots as usize * 2];
        if !self.counted() {
            return Err(Error::Invalid("trial: no counts in this run".into()));
        }
        self.read(self.maxima_at() + self.header.tokens, &mut out)?;
        Ok(out.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect())
    }
    pub(crate) fn find_term(&self, term: &str) -> Result<Found> {
        let mut d = Decoded::default();
        let range = self.prefix_range_in(term, &mut d)?;
        let mut found = Found { range: range.clone(), exact: None, documents: 0, bytes: 0 };
        if range.is_empty() {
            return Ok(found);
        }
        let b = range.start / WORDS_PER_BLOCK;
        self.decode(b..b + 1, None, &mut d)?;
        let k = range.start - d.first;
        let span = d.posting(k);
        if d.word(k) == term.as_bytes() {
            let mut head = [0; 5];
            let len = (span.1 - span.0).min(5) as usize;
            self.read(HEADER + span.0, &mut head[..len])?;
            found.documents = varint(&head, &mut 0)? as u32;
            found.exact = Some((range.start, span));
        }
        let b = (range.end - 1) / WORDS_PER_BLOCK;
        self.decode(b..b + 1, None, &mut d)?;
        found.bytes = d.posting(range.end - 1 - d.first).1 - span.0;
        Ok(found)
    }
    /// Best scores of the range's words but the exact one.
    pub(crate) fn part_maxima(&self, found: &Found) -> Result<Vec<u8>> {
        let from = found.range.start + u32::from(found.exact.is_some());
        let mut maxima = vec![0; found.range.end.saturating_sub(from) as usize];
        if !maxima.is_empty() {
            self.read(self.maxima_at() + u64::from(from), &mut maxima)?;
        }
        Ok(maxima)
    }
    /// Those of them that score over `least`, by best score.
    pub(crate) fn parts(&self, found: &Found, maxima: &[u8], least: f32) -> Result<Vec<(u8, u32, (u64, u64))>> {
        let from = found.range.start + u32::from(found.exact.is_some());
        let keep = |m: u8| f32::from(m) / super::counts::SCALE > least;
        let mut out = Vec::new();
        let mut d = Decoded::default();
        let mut at = 0;
        while at < maxima.len() {
            if !keep(maxima[at]) {
                at += 1;
                continue;
            }
            // Neighbouring dictionary blocks are read together.
            let first = (from + at as u32) / WORDS_PER_BLOCK;
            let mut last = first;
            let mut end = at + 1;
            while end < maxima.len() {
                let block = (from + end as u32) / WORDS_PER_BLOCK;
                if block > last + 1 || block - first >= RANGE_TOKENS / WORDS_PER_BLOCK {
                    break;
                }
                if keep(maxima[end]) {
                    last = block;
                }
                end += 1;
            }
            end = end.min((((last + 1) * WORDS_PER_BLOCK) - from) as usize);
            self.decode(first..last + 1, None, &mut d)?;
            for k in at..end {
                if keep(maxima[k]) {
                    let id = from + k as u32;
                    out.push((maxima[k], id, d.posting(id - d.first)));
                }
            }
            at = end;
        }
        out.sort_unstable_by_key(|x| std::cmp::Reverse((x.0, x.2.1 - x.2.0)));
        Ok(out)
    }
    pub(crate) fn maximum(&self, id: u32) -> Result<u8> {
        let mut b = [0];
        self.read(self.maxima_at() + u64::from(id), &mut b)?;
        Ok(b[0])
    }
    pub(crate) fn open_list(&self, id: u32, max: u8, span: (u64, u64)) -> Result<Scored<'_>> {
        let mut b = [0; 8];
        self.read(self.header.off_index + u64::from(id / 16) * 4, &mut b)?;
        let (mut at, end) = (u64::from(u32_at(&b, 0)), u64::from(u32_at(&b, 4)));
        let base = self.header.off_gram_postings;
        let mut window: Vec<u8> = Vec::new();
        let mut start = 0;
        let mut len = 0;
        for n in 0..=id % 16 {
            at += len;
            let need = 5.min(end - at);
            if window.is_empty() || at + need > start + window.len() as u64 {
                window.resize((end - at).min(256) as usize, 0);
                self.read(base + at, &mut window)?;
                start = at;
            }
            let mut p = (at - start) as usize;
            let from = p;
            len = varint(&window, &mut p)?;
            at += (p - from) as u64;
            let _ = n;
        }
        let mut head = [0; 5];
        let h = (span.1 - span.0).min(5) as usize;
        self.read(HEADER + span.0, &mut head[..h])?;
        let mut p = 0;
        let n = varint(&head, &mut p)? as u32;
        let mut out = Scored {
            index: self,
            n,
            max: f32::from(max) / super::counts::SCALE,
            slots: HEADER + span.0,
            slots_end: HEADER + span.1,
            counts: base + at,
            counts_end: base + at + len,
            table: Vec::new(),
            buffer: Vec::new(),
            codes: Vec::new(),
        };
        if n > 128 {
            let size = n.div_ceil(128) as usize * super::counts::ENTRY;
            let mut bytes = vec![0; size];
            self.read(out.counts, &mut bytes)?;
            out.table = bytes
                .chunks_exact(super::counts::ENTRY)
                .map(|b| (u32_at(b, 0), u32_at(b, 4), u32_at(b, 8), f32::from(b[12]) / super::counts::SCALE))
                .collect();
            out.counts += size as u64;
        } else {
            out.table.push((u32::MAX, p as u32, 0, out.max));
        }
        Ok(out)
    }
}
/// Bytes read ahead: lists of neighbouring words lie side by side.
#[derive(Default)]
struct Ahead {
    start: u64,
    bytes: Vec<u8>,
}
impl Ahead {
    fn get(&mut self, index: &WordIndex, at: u64, len: u64, end: u64) -> Result<&[u8]> {
        if at < self.start || at + len > self.start + self.bytes.len() as u64 {
            if at + len > end {
                return Err(Error::Corrupt("trial list".into()));
            }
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
pub(crate) struct Short {
    slots: Ahead,
    counts: Ahead,
    offsets: Ahead,
    /// The word after the last one read, and where its counts start.
    next: Option<(u32, u64)>,
}
impl Short {
    /// A list this short has at most 128 documents.
    pub(crate) const BYTES: u64 = 128;
    pub(crate) fn read(
        &mut self,
        index: &WordIndex,
        id: u32,
        span: (u64, u64),
        slots_end: u64,
        mut f: impl FnMut(u32, u8),
    ) -> Result<u32> {
        let (base, end) = (index.header.off_gram_postings, index.header.off_index);
        let (mut at, skip) = match self.next {
            Some((next, at)) if next <= id && id / 16 == next / 16 => (at, id - next),
            _ => {
                let at = index.header.off_index + u64::from(id / 16) * 4;
                let b = self.offsets.get(index, at, 4, index.maxima_at())?;
                (u64::from(u32_at(b, 0)), id % 16)
            }
        };
        let mut len = 0;
        for _ in 0..=skip {
            at += len;
            let b = self.counts.get(index, base + at, 5.min(end - base - at), end)?;
            let mut p = 0;
            len = varint(b, &mut p)?;
            at += p as u64;
        }
        self.next = Some((id + 1, at + len));
        let data = self.counts.get(index, base + at, len, end)?;
        let list = self.slots.get(index, HEADER + span.0, span.1 - span.0, HEADER + slots_end)?;
        let mut i = 0;
        let n = varint(list, &mut i)? as u32;
        let (mut slot, mut bad) = (0u32, false);
        let mut one = |q: u8| {
            let (mut v, mut sh) = (0, 0);
            loop {
                let Some(&y) = list.get(i) else {
                    bad = true;
                    return;
                };
                i += 1;
                v |= u32::from(y & 127) << sh;
                if y < 128 {
                    break;
                }
                sh += 7;
            }
            slot += v;
            f(slot, q);
        };
        if data.is_empty() {
            (0..n).for_each(|_| one(0));
        } else {
            codes(data, n as usize, one);
        }
        if bad { Err(Error::Corrupt("trial gaps".into())) } else { Ok(n) }
    }
}
impl Scored<'_> {
    pub(crate) fn blocks(&self) -> usize {
        self.table.len()
    }
    pub(crate) fn best(&self, b: usize) -> f32 {
        self.table[b].3
    }
    pub(crate) fn last(&self, b: usize) -> u32 {
        self.table[b].0
    }
    pub(crate) fn from(&self, b: usize) -> u32 {
        if b == 0 { 0 } else { self.table[b - 1].0 + 1 }
    }
    /// The block that may hold `slot`.
    pub(crate) fn at(&self, slot: u32) -> usize {
        self.table.partition_point(|t| t.0 < slot)
    }
    #[inline(always)]
    pub(crate) fn block(&mut self, b: usize, mut f: impl FnMut(u32, u8)) -> Result<()> {
        let t = self.table[b];
        let next = self.table.get(b + 1);
        let from = self.slots + u64::from(t.1);
        let to = next.map_or(self.slots_end, |n| self.slots + u64::from(n.1));
        self.buffer.resize((to - from) as usize, 0);
        self.index.read(from, &mut self.buffer)?;
        let from = self.counts + u64::from(t.2);
        let to = next.map_or(self.counts_end, |n| self.counts + u64::from(n.2));
        self.codes.resize((to - from) as usize, 0);
        self.index.read(from, &mut self.codes)?;
        let n = (self.n as usize - b * 128).min(128);
        let mut slot = if b == 0 { 0 } else { self.table[b - 1].0 };
        let (g, mut i) = (&self.buffer, 0);
        let mut next = || -> Option<u32> {
            let (mut v, mut sh) = (0, 0);
            loop {
                let y = *g.get(i)?;
                i += 1;
                v |= u32::from(y & 127) << sh;
                if y < 128 {
                    slot += v;
                    return Some(slot);
                }
                sh += 7;
            }
        };
        if self.codes.is_empty() {
            for _ in 0..n {
                f(next().ok_or_else(|| Error::Corrupt("trial gaps".into()))?, 0);
            }
        } else {
            let mut ok = true;
            codes(&self.codes, n, |q| match next() {
                Some(s) => f(s, q),
                None => ok = false,
            });
            if !ok {
                return Err(Error::Corrupt("trial gaps".into()));
            }
        }
        Ok(())
    }
}

impl Short {
    /// The list's documents that `keep` takes, with their counts. The counts
    /// are read only when there is one.
    pub(crate) fn matching(
        &mut self,
        index: &WordIndex,
        id: u32,
        span: (u64, u64),
        slots_end: u64,
        mut keep: impl FnMut(u32) -> bool,
        mut f: impl FnMut(u32, u8),
    ) -> Result<u32> {
        let list = self.slots.get(index, HEADER + span.0, span.1 - span.0, HEADER + slots_end)?;
        let (mut i, mut slot, mut n) = (0, 0, 0);
        let count = varint(list, &mut i)? as u32;
        let mut any = false;
        while i < list.len() {
            slot += varint(list, &mut i)? as u32;
            any |= keep(slot);
            n += 1;
        }
        if n != count {
            return Err(Error::Corrupt("trial gaps".into()));
        }
        if any {
            self.read(index, id, span, slots_end, |s, q| if keep(s) { f(s, q) })?;
        }
        Ok(n)
    }
}

/// Length codes, read a page at a time when asked for.
pub(crate) struct Lengths<'a> {
    index: &'a WordIndex,
    codes: Vec<u16>,
    pages: Vec<bool>,
}
impl WordIndex {
    pub(crate) fn lengths_on_demand(&self) -> Result<Lengths<'_>> {
        if !self.counted() {
            return Err(Error::Invalid("trial: no counts in this run".into()));
        }
        let n = self.header.binding.slots as usize;
        Ok(Lengths { index: self, codes: vec![0; n], pages: vec![false; n.div_ceil(1024)] })
    }
}
impl Lengths<'_> {
    #[inline(always)]
    pub(crate) fn of(&mut self, slot: u32) -> u16 {
        if !self.pages[slot as usize / 1024] {
            self.page(slot as usize / 1024);
        }
        self.codes[slot as usize]
    }
    pub(crate) fn len(&self) -> usize {
        self.codes.len()
    }
    #[cold]
    fn page(&mut self, page: usize) {
        let from = page * 1024;
        let to = (from + 1024).min(self.codes.len());
        let mut b = vec![0; (to - from) * 2];
        let at = self.index.maxima_at() + self.index.header.tokens + from as u64 * 2;
        self.index.read(at, &mut b).unwrap(); // trial
        for (c, b) in self.codes[from..to].iter_mut().zip(b.as_chunks::<2>().0) {
            *c = u16::from_le_bytes(*b);
        }
        self.pages[page] = true;
    }
}

/// The best score of one term over a document's own words: its whole word, or
/// with `part` the words it starts.
pub(crate) fn term_score(title: &str, text: &str, term: &str, part: bool, document: u16) -> f32 {
    let mut words: Vec<(&str, u32)> = Vec::new();
    let marked = words_of(title).map(|w| (w, 1 << 31 | 1));
    for (word, add) in marked.chain(words_of(text).map(|w| (w, 1))) {
        if !(word.starts_with(term) && (part || word.len() == term.len())) {
            continue;
        }
        match words.iter_mut().find(|x| x.0 == word) {
            Some(x) => x.1 = (x.1 | (add & 1 << 31)) + (add & 0x7fff_ffff),
            None => words.push((word, add)),
        }
    }
    let table = super::counts::Scores::new();
    words
        .iter()
        .map(|x| table.of(document, super::counts::code(x.1)))
        .fold(0.0, f32::max)
}
