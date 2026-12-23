//! Trial: best documents first. Up to four terms, no filters.
//! A term scores its whole word where a document has it, else the best of
//! the words it starts, at PART.
use super::*;
use crate::segment::counts;
use crate::segment::words::{Found, Lengths, Scored, Short, WordIndex, term_score};

const PART: f32 = 0.3;
type List = (u8, u32, (u64, u64));
/// The short lists of `lists`, in word order, and the end of the last.
fn split_short(lists: &mut Vec<List>) -> (Vec<List>, u64) {
    let mut short: Vec<List> = Vec::new();
    lists.retain(|l| {
        let long = l.2.1 - l.2.0 > Short::BYTES;
        if !long {
            short.push(*l);
        }
        long
    });
    if short.len() < 8 {
        lists.append(&mut short);
        lists.sort_unstable_by_key(|x| std::cmp::Reverse((x.0, x.2.1 - x.2.0)));
    }
    short.sort_unstable_by_key(|l| l.1);
    let end = short.last().map_or(0, |l| l.2.1);
    (short, end)
}
struct Top {
    v: Vec<(f32, u64)>,
    k: usize,
    prune: bool,
}
impl Top {
    /// What a document has to beat.
    fn min(&self) -> f32 {
        if self.v.len() < self.k || !self.prune { -1.0 } else { self.v[self.k - 1].0 }
    }
    fn add(&mut self, s: f32, d: u64) {
        if self.v.len() == self.k && (s, d) <= self.v[self.k - 1] {
            return;
        }
        if let Some(i) = self.v.iter().position(|x| x.1 == d) {
            if self.v[i].0 >= s {
                return;
            }
            self.v.remove(i);
        } else if self.v.len() == self.k {
            self.v.pop();
        }
        let at = self.v.partition_point(|x| *x > (s, d));
        self.v.insert(at, (s, d));
    }
}
struct Run<'a> {
    n: u64,
    index: &'a DiskIndex,
    names: &'a [&'a str],
    words: &'a WordIndex,
    lengths: Lengths<'a>,
    mask: Vec<u64>,
    terms: Vec<Found>,
    maxima: Vec<Option<Vec<u8>>>,
}
#[derive(Default, Debug, Clone)]
pub struct RelevanceWork {
    pub records: u64,
    pub lists: u64,
    pub documents: u64,
    pub find_us: u64,
    pub weights: Vec<f32>,
}
impl Run<'_> {
    /// The best score of the term's words.
    fn best(&mut self, term: usize, part: bool) -> Result<f32> {
        let best = if part {
            if self.maxima[term].is_none() {
                self.maxima[term] = Some(self.words.part_maxima(&self.terms[term])?);
            }
            self.maxima[term].as_ref().unwrap().iter().copied().max().unwrap_or(0)
        } else {
            match self.terms[term].exact {
                Some((id, _)) => self.words.maximum(id)?,
                None => 0,
            }
        };
        Ok(f32::from(best) / counts::SCALE)
    }
    fn lists(&self, term: usize, part: bool, least: f32) -> Result<Vec<List>> {
        if part {
            return self.words.parts(&self.terms[term], self.maxima[term].as_ref().unwrap(), least);
        }
        Ok(match self.terms[term].exact {
            Some((id, span)) => vec![(self.words.maximum(id)?, id, span)],
            None => vec![],
        })
    }
    /// Bytes of the term's lists.
    fn bytes(&self, term: usize, part: bool) -> u64 {
        let f = &self.terms[term];
        let whole = f.exact.map_or(0, |(_, s)| s.1 - s.0);
        if part { f.bytes - whole } else { whole }
    }
    fn whole(&self, term: usize) -> Result<Option<Scored<'_>>> {
        self.terms[term]
            .exact
            .map(|(id, span)| self.words.open_list(id, 255, span))
            .transpose()
    }
    fn hidden(&self, slot: u32) -> bool {
        self.mask[slot as usize / 64] >> (slot % 64) & 1 == 1
    }
}
/// Keeps the candidates (slot order) that `list` does not have.
fn without(found: &mut Vec<(u32, f32)>, list: &mut Scored, work: &mut RelevanceWork) -> Result<()> {
    let mut out = Vec::with_capacity(found.len());
    let (mut i, mut slots) = (0, Vec::with_capacity(128));
    while i < found.len() {
        let b = list.at(found[i].0);
        if b == list.blocks() {
            out.extend_from_slice(&found[i..]);
            break;
        }
        slots.clear();
        list.block(b, |s, _| slots.push(s))?;
        work.records += slots.len() as u64;
        let last = list.last(b);
        let mut k = 0;
        while i < found.len() && found[i].0 <= last {
            while k < slots.len() && slots[k] < found[i].0 {
                k += 1;
            }
            if k == slots.len() || slots[k] != found[i].0 {
                out.push(found[i]);
            }
            i += 1;
        }
    }
    *found = out;
    Ok(())
}
impl Database {
    /// (score, run and slot) of the best `k`, and the work done.
    pub fn trial_relevance_ids(
        &self,
        text: &str,
        k: usize,
        prune: bool,
    ) -> Result<(Vec<(f32, u64)>, RelevanceWork)> {
        let started = std::time::Instant::now();
        let folded = crate::index::fold(text);
        let terms_text: Vec<&str> = folded
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let terms = &terms_text;
        if terms.is_empty() || terms.len() > 4 {
            return Err(Error::Invalid("trial: one to four terms".into()));
        }
        let mut work = RelevanceWork::default();
        let mut found = Vec::new();
        let mut documents = 0u64;
        for (n, run) in self.runs.iter().enumerate() {
            let words = run
                .index
                .word_index()
                .ok_or_else(|| Error::Invalid("trial: no words".into()))?;
            documents += words.slots();
            let terms: Vec<Found> =
                terms.iter().map(|t| words.find_term(t)).collect::<Result<_>>()?;
            found.push((n, words, terms));
        }
        let idf: Vec<f32> = (0..terms.len())
            .map(|t| {
                let exact: u64 = found.iter().map(|r| u64::from(r.2[t].documents)).sum();
                let df = if exact > 0 {
                    exact
                } else {
                    found.iter().map(|r| r.2[t].bytes).sum::<u64>().min(documents / 2).max(1)
                } as f32;
                (1.0 + (documents as f32 - df + 0.5) / (df + 0.5)).ln()
            })
            .collect();
        let mut runs: Vec<Run> = found
            .into_iter()
            .filter(|(_, _, terms)| terms.iter().all(|f| !f.range.is_empty()))
            .map(|(n, words, terms)| {
                Ok(Run {
                    n: n as u64,
                    index: &self.runs[n].index,
                    names: &terms_text,
                    words,
                    lengths: words.lengths_on_demand()?,
                    mask: self.first_mask(n)?,
                    maxima: terms.iter().map(|_| None).collect(),
                    terms,
                })
            })
            .collect::<Result<_>>()?;
        runs.sort_by_key(|r| std::cmp::Reverse(r.lengths.len()));
        work.weights.clone_from(&idf);
        work.find_us = started.elapsed().as_micros() as u64;
        let mut top = Top { v: Vec::new(), k, prune };
        if terms.len() == 1 {
            one(&mut runs, idf[0], &mut top, &mut work)?;
            return Ok((top.v, work));
        }
        // Bit t of a tier: term t by the words it starts.
        let weight = |t: usize, tier: usize| idf[t] * if tier >> t & 1 == 1 { PART } else { 1.0 };
        let most = |tier: usize| (0..idf.len()).map(|t| weight(t, tier)).sum::<f32>() * counts::MOST;
        let mut tiers: Vec<usize> = (0..1 << terms.len()).collect();
        tiers.sort_by(|a, b| most(*b).total_cmp(&most(*a)));
        let mut room = Room::default();
        for tier in tiers {
            if most(tier) <= top.min() {
                break;
            }
            let w: Vec<f32> = (0..idf.len()).map(|t| weight(t, tier)).collect();
            for r in &mut runs {
                together(r, tier, &w, &mut top, &mut work, &mut room)?;
            }
        }
        Ok((top.v, work))
    }
    /// The best `k` with their documents.
    pub fn trial_relevance(&self, text: &str, k: usize) -> Result<Vec<(f32, crate::StoredDocument)>> {
        let (ids, _) = self.trial_relevance_ids(text, k, true)?;
        ids.into_iter()
            .map(|(s, d)| {
                let run = &self.runs[(d >> 32) as usize];
                Ok((s, run.index.read_document(d as u32)?))
            })
            .collect()
    }
}
fn one(runs: &mut [Run], idf: f32, top: &mut Top, work: &mut RelevanceWork) -> Result<()> {
    let table = counts::Scores::new();
    for part in [false, true] {
        let w = idf * if part { PART } else { 1.0 };
        for r in &mut *runs {
            if w * counts::MOST <= top.min() {
                break;
            }
            if r.best(0, part)? == 0.0 {
                continue;
            }
            let lists = r.lists(0, part, top.min() / w)?;
            let mut hits: Vec<(u32, f32)> = Vec::new();
            for (max, id, span) in lists {
                if f32::from(max) / counts::SCALE * w <= top.min() {
                    break;
                }
                let mut l = r.words.open_list(id, max, span)?;
                work.lists += 1;
                for b in (0..l.blocks()).rev() {
                    if l.best(b) * w <= top.min() {
                        continue;
                    }
                    work.records += 128.min(u64::from(l.n) - b as u64 * 128);
                    hits.clear();
                    let least = top.min();
                    let (lengths, mask) = (&mut r.lengths, &r.mask);
                    l.block(b, |s, q| {
                        let v = table.of(lengths.of(s), q) * w;
                        if v > least && mask[s as usize / 64] >> (s % 64) & 1 == 0 {
                            hits.push((s, v));
                        }
                    })?;
                    if part && !hits.is_empty() && let Some(mut whole) = r.whole(0)? {
                        without(&mut hits, &mut whole, work)?;
                    }
                    for &(s, v) in &hits {
                        top.add(v, r.n << 32 | u64::from(s));
                    }
                }
            }
        }
    }
    Ok(())
}
/// Per-slot scratch, kept clear between uses.
#[derive(Default)]
struct Room {
    /// Slots of the candidates.
    bits: Vec<u64>,
    /// Their scores, and the best with the next term.
    score: Vec<f32>,
    now: Vec<f32>,
    /// The best score of each 128 slots.
    near: Vec<f32>,
}
impl Room {
    fn fit(&mut self, slots: usize) {
        if self.score.len() < slots {
            self.bits.resize(slots.div_ceil(64), 0);
            self.score.resize(slots, 0.0);
            self.now.resize(slots, 0.0);
            self.near.resize(slots.div_ceil(128), 0.0);
        }
    }
    fn set(&mut self, found: &[(u32, f32)]) {
        for &(s, v) in found {
            let s = s as usize;
            self.bits[s / 64] |= 1 << (s % 64);
            self.score[s] = v;
            self.near[s / 128] = self.near[s / 128].max(v);
        }
    }
    fn clear(&mut self, found: &[(u32, f32)]) {
        for &(s, _) in found {
            let s = s as usize;
            self.bits[s / 64] = 0;
            self.score[s] = 0.0;
            self.now[s] = 0.0;
            self.near[s / 128] = 0.0;
        }
    }
}
/// One tier of one run: the documents that have every term in its form.
fn together(
    r: &mut Run,
    tier: usize,
    weights: &[f32],
    top: &mut Top,
    work: &mut RelevanceWork,
    room: &mut Room,
) -> Result<()> {
    let part = |t: usize| tier >> t & 1 == 1;
    let n = weights.len();
    let mut best = vec![0f32; n];
    for t in 0..n {
        best[t] = r.best(t, part(t))? * weights[t];
        if best[t] == 0.0 {
            return Ok(());
        }
    }
    let all: f32 = best.iter().sum();
    if all <= top.min() {
        return Ok(());
    }
    // The term with the fewest bytes first.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&t| r.bytes(t, part(t)));
    let t = order.remove(0);
    let rest = all - best[t];
    let lists = r.lists(t, part(t), (top.min() - rest) / weights[t])?;
    let mut others = Vec::new();
    for &t in &order {
        if !part(t) {
            for l in r.lists(t, false, 0.0)? {
                others.push((weights[t], best[t], r.words.open_list(l.1, l.0, l.2)?));
            }
        }
    }
    let mut found = first(r, lists, weights[t], rest, &mut others, top, work)?;
    for t in (0..n).filter(|&t| part(t)) {
        if !found.is_empty() && let Some(mut whole) = r.whole(t)? {
            without(&mut found, &mut whole, work)?;
        }
    }
    if found.is_empty() {
        return Ok(());
    }
    let bytes: u64 = order.iter().filter(|t| part(**t)).map(|&t| r.bytes(t, true)).sum();
    read(r, &order, tier, weights, &best, rest, bytes / BUDGET(), &mut found, top, work)?;
    if found.is_empty() {
        return Ok(());
    }
    room.fit(r.lengths.len());
    room.set(&found);
    let done = narrow(r, order, tier, weights, &best, rest, &mut found, top, work, room);
    room.clear(&found);
    done
}
/// List bytes whose reading costs as much as one document's without its
/// words, which cost about six bytes each.
const DOCUMENT_COST: u64 = 1000;
/// Longer documents are not read for their score.
const DOCUMENT_WORDS: u32 = 50_000;
/// Scores the best candidates by their own text, for no more than `budget`
/// bytes of the other terms' lists. Leaves those that can still get in.
#[allow(clippy::too_many_arguments)]
fn read(
    r: &mut Run,
    order: &[usize],
    tier: usize,
    weights: &[f32],
    best: &[f32],
    rest: f32,
    mut budget: u64,
    found: &mut Vec<(u32, f32)>,
    top: &mut Top,
    work: &mut RelevanceWork,
) -> Result<()> {
    if budget < DOCUMENT_COST {
        return Ok(());
    }
    found.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
    let mut left = Vec::new();
    'next: for (slot, mut v) in found.drain(..) {
        if v + rest <= top.min() {
            break;
        }
        let words = counts::document_words(r.lengths.of(slot));
        let cost = DOCUMENT_COST + 6 * u64::from(words);
        if words > DOCUMENT_WORDS || cost > budget {
            left.push((slot, v));
            continue;
        }
        budget -= cost;
        work.documents += 1;
        let d = r.index.read_document(slot)?.document;
        let (title, text) = (crate::index::fold(&d.title), crate::index::fold_body(&d.text));
        let mut rest = rest;
        for &t in order {
            rest -= best[t];
            let s = term_score(&title, &text, r.names[t], tier >> t & 1 == 1, r.lengths.of(slot));
            v += s * weights[t];
            if s == 0.0 || v + rest <= top.min() {
                continue 'next;
            }
        }
        top.add(v, r.n << 32 | u64::from(slot));
    }
    left.retain(|x| x.1 + rest > top.min());
    left.sort_unstable_by_key(|x| x.0);
    *found = left;
    Ok(())
}
/// Documents of the first term that can still get in, in slot order.
fn first(
    r: &mut Run,
    mut lists: Vec<List>,
    w: f32,
    rest: f32,
    others: &mut [(f32, f32, Scored)],
    top: &Top,
    work: &mut RelevanceWork,
) -> Result<Vec<(u32, f32)>> {
    let table = counts::Scores::new();
    let least = (top.min() - rest).max(0.0);
    let alone = lists.len() == 1;
    let mut found: Vec<(u32, f32)> = Vec::new();
    let (lengths, mask) = (&mut r.lengths, &r.mask);
    let mut hit = |s: u32, q: u8| {
        let v = table.of(lengths.of(s), q) * w;
        if v > least && mask[s as usize / 64] >> (s % 64) & 1 == 0 {
            found.push((s, v));
        }
    };
    let (short, end) = split_short(&mut lists);
    for (max, id, span) in lists {
        let mut l = r.words.open_list(id, max, span)?;
        work.lists += 1;
        for b in 0..l.blocks() {
            if l.blocks() > 1 {
                // Whole words: their blocks rule out blocks of this list.
                let (from, to) = (l.from(b), l.last(b));
                let mut bound = l.best(b) * w + rest;
                let mut none = false;
                for (w, best, o) in &*others {
                    let mut m = 0f32;
                    for k in o.at(from)..o.blocks() {
                        m = m.max(o.best(k));
                        if o.last(k) >= to {
                            break;
                        }
                    }
                    none |= m == 0.0;
                    bound += m * w - best;
                }
                if none || bound <= top.min() {
                    continue;
                }
            }
            work.records += 128.min(u64::from(l.n) - b as u64 * 128);
            l.block(b, &mut hit)?;
        }
    }
    let mut reader = Short::default();
    for (_, id, span) in short {
        work.lists += 1;
        work.records += u64::from(reader.read(r.words, id, span, end, &mut hit)?);
    }
    if !alone {
        if found.len() > r.lengths.len() / 16 {
            let mut score = vec![0f32; r.lengths.len()];
            for &(s, v) in &found {
                score[s as usize] = score[s as usize].max(v);
            }
            found.clear();
            found.extend(score.iter().enumerate().filter(|x| *x.1 > 0.0).map(|(s, v)| (s as u32, *v)));
        } else {
            found.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
            found.dedup_by_key(|x| x.0);
        }
    }
    Ok(found)
}
/// The other terms, one after another, over the candidates in `room`.
#[allow(clippy::too_many_arguments)]
fn narrow(
    r: &mut Run,
    order: Vec<usize>,
    tier: usize,
    weights: &[f32],
    best: &[f32],
    mut rest: f32,
    found: &mut Vec<(u32, f32)>,
    top: &mut Top,
    work: &mut RelevanceWork,
    room: &mut Room,
) -> Result<()> {
    let table = counts::Scores::new();
    let steps = order.len();
    let run = r.n << 32;
    for (step, t) in order.into_iter().enumerate() {
        rest -= best[t];
        let w = weights[t];
        let last = step + 1 == steps;
        let high = found.iter().fold(0f32, |a, x| a.max(x.1));
        let mut lists = r.lists(t, tier >> t & 1 == 1, (top.min() - rest - high) / w)?;
        let (short, end) = split_short(&mut lists);
        let Room { bits, score, now, near } = &mut *room;
        let lengths = &mut r.lengths;
        let mut hit = |s: u32, q: u8, top: &mut Top| {
            let v = score[s as usize] + table.of(lengths.of(s), q) * w;
            if !last {
                let f = &mut now[s as usize];
                *f = f.max(v);
            } else if v > top.min() {
                top.add(v, run | u64::from(s));
            }
        };
        let has = |s: u32| bits[s as usize / 64] >> (s % 64) & 1 == 1;
        for (max, id, span) in lists {
            let max = f32::from(max) / counts::SCALE * w;
            if high + max + rest <= top.min() {
                break;
            }
            let mut l = r.words.open_list(id, (max / w * counts::SCALE).round() as u8, span)?;
            work.lists += 1;
            for b in (0..l.blocks()).rev() {
                if l.blocks() > 1 {
                    let m = near[l.from(b) as usize / 128..=l.last(b) as usize / 128]
                        .iter()
                        .fold(0f32, |a, &b| a.max(b));
                    if m == 0.0 || m + l.best(b) * w + rest <= top.min() {
                        continue;
                    }
                }
                work.records += 128.min(u64::from(l.n) - b as u64 * 128);
                l.block(b, |s, q| {
                    if has(s) {
                        hit(s, q, top);
                    }
                })?;
            }
        }
        let mut reader = Short::default();
        for (max, id, span) in short {
            let need = top.min() - rest - f32::from(max) / counts::SCALE * w;
            if high <= need {
                continue;
            }
            work.lists += 1;
            let n = reader.matching(r.words, id, span, end, |s| has(s) && score[s as usize] > need, |s, q| {
                hit(s, q, top)
            })?;
            work.records += u64::from(n);
        }
        if last {
            return Ok(());
        }
        let least = top.min() - rest;
        let next: Vec<(u32, f32)> = found
            .iter()
            .map(|x| (x.0, room.now[x.0 as usize]))
            .filter(|x| x.1 > 0.0 && x.1 > least)
            .collect();
        room.clear(found);
        *found = next;
        if found.is_empty() {
            return Ok(());
        }
        room.set(found);
    }
    Ok(())
}
#[allow(non_snake_case)]
fn BUDGET() -> u64 {
    static B: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *B.get_or_init(|| std::env::var("BUDGET").map_or(3, |v| v.parse().unwrap()))
}
