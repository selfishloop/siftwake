//! Trial: best documents first. One or two terms, no filters.
use super::*;
use crate::segment::counts;
use crate::segment::words::{Found, Scored, WordIndex};

const PART: f32 = 0.3;
struct Top {
    v: Vec<(f32, u64)>,
    k: usize,
}
impl Top {
    fn min(&self) -> f32 {
        if self.v.len() < self.k { -1.0 } else { self.v[self.k - 1].0 }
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
    words: &'a WordIndex,
    lengths: Vec<u16>,
    mask: Vec<u64>,
    terms: Vec<Found>,
    maxima: Vec<Option<Vec<u8>>>,
}
#[derive(Default, Debug, Clone, Copy)]
pub struct RelevanceWork {
    pub records: u64,
    pub lists: u64,
    pub find_us: u64,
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
    fn lists(&self, term: usize, part: bool, least: f32) -> Result<Vec<(u8, u32, (u64, u64))>> {
        if part {
            return self.words.parts(&self.terms[term], self.maxima[term].as_ref().unwrap(), least);
        }
        Ok(match self.terms[term].exact {
            Some((id, span)) => vec![(self.words.maximum(id)?, id, span)],
            None => vec![],
        })
    }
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
        let terms: Vec<&str> = folded
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        if terms.is_empty() || terms.len() > 2 {
            return Err(Error::Invalid("trial: one or two terms".into()));
        }
        let mut work = RelevanceWork::default();
        let mut runs = Vec::new();
        let mut documents = 0u64;
        for (n, run) in self.runs.iter().enumerate() {
            let words = run
                .index
                .word_index()
                .ok_or_else(|| Error::Invalid("trial: no words".into()))?;
            documents += words.slots();
            let found: Vec<Found> =
                terms.iter().map(|t| words.find_term(t)).collect::<Result<_>>()?;
            if found.iter().any(|f| f.range.is_empty()) {
                continue_none(&mut runs, n, found);
                continue;
            }
            runs.push((n, Some(words), found));
        }
        let idf: Vec<f32> = (0..terms.len())
            .map(|t| {
                let exact: u64 = runs.iter().map(|r| u64::from(r.2[t].documents)).sum();
                let df = if exact > 0 {
                    exact
                } else {
                    runs.iter().map(|r| r.2[t].bytes).sum::<u64>().min(documents / 2).max(1)
                } as f32;
                (1.0 + (documents as f32 - df + 0.5) / (df + 0.5)).ln()
            })
            .collect();
        let mut runs: Vec<Run> = runs
            .into_iter()
            .filter_map(|(n, words, terms)| words.map(|w| (n, w, terms)))
            .map(|(n, words, terms)| {
                Ok(Run {
                    n: n as u64,
                    words,
                    lengths: words.lengths()?,
                    mask: self.first_mask(n)?,
                    maxima: terms.iter().map(|_| None).collect(),
                    terms,
                })
            })
            .collect::<Result<_>>()?;
        runs.sort_by_key(|r| std::cmp::Reverse(r.lengths.len()));
        work.find_us = started.elapsed().as_micros() as u64;
        let table = counts::Scores::new();
        let mut top = Top { v: Vec::new(), k };
        if terms.len() == 1 {
            for part in [false, true] {
                let w = idf[0] * if part { PART } else { 1.0 };
                for r in &mut runs {
                    if prune && w * counts::MOST <= top.min() {
                        break;
                    }
                    if r.best(0, part)? == 0.0 {
                        continue;
                    }
                    let least = if prune { top.min() / w } else { -1.0 };
                    for (max, id, span) in r.lists(0, part, least)? {
                        if prune && f32::from(max) / counts::SCALE * w <= top.min() {
                            break;
                        }
                        let mut l = r.words.open_list(id, max, span)?;
                        work.lists += 1;
                        for b in (0..l.blocks()).rev() {
                            if prune && l.best(b) * w <= top.min() {
                                continue;
                            }
                            work.records += 128.min(u64::from(l.n) - b as u64 * 128);
                            l.block(b, |s, q| {
                                let v = table.of(r.lengths[s as usize], q) * w;
                                if v > top.min() && r.mask[s as usize / 64] >> (s % 64) & 1 == 0 {
                                    top.add(v, r.n << 32 | u64::from(s));
                                }
                            })?;
                        }
                    }
                }
            }
            return Ok((top.v, work));
        }
        let weight = |t: usize, part: bool| idf[t] * if part { PART } else { 1.0 };
        let mut tiers = [(false, false), (false, true), (true, false), (true, true)];
        tiers.sort_by(|a, b| {
            let v = |x: &(bool, bool)| weight(0, x.0) + weight(1, x.1);
            v(b).total_cmp(&v(a))
        });
        for (p0, p1) in tiers {
            for r in &mut runs {
                if prune && (weight(0, p0) + weight(1, p1)) * counts::MOST <= top.min() {
                    break;
                }
                let (mut wa, mut wb) = (weight(0, p0), weight(1, p1));
                let (ba, bb) = (r.best(0, p0)?, r.best(1, p1)?);
                if ba == 0.0 || bb == 0.0 || (prune && ba * wa + bb * wb <= top.min()) {
                    continue;
                }
                let least = |other: f32, w: f32| if prune { (top.min() - other) / w } else { -1.0 };
                let (mut a, mut b) =
                    (r.lists(0, p0, least(bb * wb, wa))?, r.lists(1, p1, least(ba * wa, wb))?);
                if a.is_empty() || b.is_empty() {
                    continue;
                }
                let bytes = |x: &[(u8, u32, (u64, u64))]| x.iter().map(|x| x.2.1 - x.2.0).sum::<u64>();
                if bytes(&a) > bytes(&b) {
                    (a, b, wa, wb) = (b, a, wb, wa);
                }
                let slots = r.lengths.len();
                let mut first = vec![0f32; slots];
                let mut near = vec![0f32; slots.div_ceil(128)];
                let mut best = 0f32;
                // Whole word with whole word: the smaller list's own blocks
                // are ruled out with the other's bounds.
                let mut other: Option<Scored> = None;
                if b.len() == 1 {
                    other = Some(r.words.open_list(b[0].1, b[0].0, b[0].2)?);
                }
                for (max, id, span) in a {
                    let mut l = r.words.open_list(id, max, span)?;
                    work.lists += 1;
                    for k in 0..l.blocks() {
                        if prune && let Some(o) = &other {
                            let (from, to) = (l.from(k), l.last(k));
                            let mut bound = 0f32;
                            for m in o.at(from)..o.blocks() {
                                bound = bound.max(o.best(m));
                                if o.last(m) >= to {
                                    break;
                                }
                            }
                            if bound == 0.0 || l.best(k) * wa + bound * wb <= top.min() {
                                continue;
                            }
                        }
                        work.records += 128.min(u64::from(l.n) - k as u64 * 128);
                        l.block(k, |s, q| {
                            let v = table.of(r.lengths[s as usize], q) * wa;
                            best = best.max(v);
                            let f = &mut first[s as usize];
                            *f = f.max(v);
                            let n = &mut near[s as usize / 128];
                            *n = n.max(v);
                        })?;
                    }
                }
                for (max, id, span) in b {
                    if prune && best + f32::from(max) / counts::SCALE * wb <= top.min() {
                        break;
                    }
                    let mut l = match other.take() {
                        Some(l) => l,
                        None => r.words.open_list(id, max, span)?,
                    };
                    work.lists += 1;
                    for k in (0..l.blocks()).rev() {
                        if prune && l.blocks() > 1 {
                            let m = near[l.from(k) as usize / 128..=l.last(k) as usize / 128]
                                .iter()
                                .fold(0f32, |a, &b| a.max(b));
                            if m == 0.0 || m + l.best(k) * wb <= top.min() {
                                continue;
                            }
                        }
                        work.records += 128.min(u64::from(l.n) - k as u64 * 128);
                        l.block(k, |s, q| {
                            let v = first[s as usize];
                            if v > 0.0 {
                                let v =
                                    v + table.of(r.lengths[s as usize], q) * wb;
                                if v > top.min() && r.mask[s as usize / 64] >> (s % 64) & 1 == 0 {
                                    top.add(v, r.n << 32 | u64::from(s));
                                }
                            }
                        })?;
                    }
                }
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
fn continue_none<'a>(
    runs: &mut Vec<(usize, Option<&'a WordIndex>, Vec<Found>)>,
    n: usize,
    found: Vec<Found>,
) {
    runs.push((n, None, found));
}
