//! Best documents first (`Sort::Relevance`).
//!
//! The text is cut into terms of letters and digits; a term like "e-posta"
//! gives two, and the documents found are then checked for the whole of it.
//! A document's score is the sum over the terms. A term scores its whole word
//! where the document has that, and only else the best of the words the
//! matching mode takes for it, at `PART`. Scores are integers, so their sums
//! do not depend on the order of the terms; equal ones go by key.
//!
//! How rare a term is comes from the word dictionaries of the snapshot,
//! replaced versions included until a merge drops them. Documents outside a
//! dictionary (the light layer, a run whose dictionary is missing) are read
//! and scored the same.
//!
//! Dictionary runs are searched in tiers: whole words of every term first,
//! then each choice of terms by parts, from the highest possible score down.
//! Every list says how much its blocks can score at most, so the search ends
//! once nothing left can get into the page.
use super::*;
use crate::segment::counts::{MOST, Scores};
use crate::segment::first::{Candidates, Verifier};
use crate::segment::words::WordIndex;
use crate::segment::words::relevance::{
    LIST, Lengths, Parts, Postings, ShortLists, TermScore, TermWords, WordList, document_scores,
    text_scores,
};
use crate::{Count, MatchTotal, Page, SearchExecution, Sort};

/// Weight of a word that only holds the term, against the word itself.
const PART: f32 = 0.3;
/// Share of the most points of a document with parts of every term that the
/// first search of `broad` terms asks for. Measured: the last document of ten
/// has 0.65 to 1 of them.
const FIRST: f64 = 0.6;
/// More terms than this are not searched in tiers: those double with each.
const TIERED: usize = 4;
/// List bytes that cost as much to read as one document without its words,
/// and as each of its words.
const DOCUMENT_COST: u64 = 1000;
const WORD_COST: u64 = 6;
/// What to spend on reading documents before the lists of a term's parts of
/// `bytes` in all. More for words that contain the term: those are spread over
/// the file, and their bytes a low guess.
fn read_budget(parts: Parts, bytes: u64) -> u64 {
    match parts {
        Parts::Inside => bytes * 2,
        Parts::None | Parts::Start => bytes * 2 / 3,
    }
}

/// Looks up the words that contain a term, which is dear, for the terms that
/// `wanted` takes and where it is not done.
fn read_inside(
    terms: &[Term],
    wanted: impl Fn(usize) -> bool,
    mut dictionaries: Vec<(&DiskIndex, &WordIndex, &mut Vec<TermWords>)>,
    token: Option<&CancelToken>,
) -> Result<()> {
    let mut todo = Vec::new();
    for (d, (_, _, found)) in dictionaries.iter().enumerate() {
        let unread = (0..terms.len()).filter(|&t| wanted(t) && found[t].is_unread());
        todo.extend(unread.map(|t| (d, t)));
    }
    if todo.is_empty() {
        return Ok(());
    }
    let (ids, _) = super::ahead::side_by_side(&todo, |&(d, t)| {
        crate::cancel::check(token)?;
        let (_, words, found) = &dictionaries[d];
        words.read_inside(&terms[t].text, &found[t])
    });
    for ((d, t), ids) in todo.into_iter().zip(ids) {
        let (index, _, found) = &mut dictionaries[d];
        found[t].set_inside(index.cache_result(crate::segment::DAMAGED_WORDS, ids)?);
    }
    Ok(())
}

struct Term {
    text: String,
    parts: Parts,
}
/// The terms that score, and the query terms to check on each document.
fn terms_of(q: &Query) -> (Vec<Term>, Vec<String>) {
    let mut terms: Vec<Term> = Vec::new();
    let mut checked = Vec::new();
    let loose = match q.matching {
        crate::Match::Word => Parts::None,
        crate::Match::Prefix => Parts::Start,
        crate::Match::Substring => Parts::Inside,
    };
    let mut add = |text: &str, parts: Parts| {
        if !terms.iter().any(|t| t.text == text && t.parts == parts) {
            terms.push(Term {
                text: text.into(),
                parts,
            });
        }
    };
    for term in q.text.split_whitespace().map(crate::index::fold) {
        if !term.is_empty() && term.chars().all(char::is_alphanumeric) {
            add(&term, loose);
            continue;
        }
        let words: Vec<&str> = (term.split(|c: char| !c.is_alphanumeric()))
            .filter(|w| !w.is_empty())
            .collect();
        for (n, word) in words.iter().enumerate() {
            // Only a word at the edge of the term may go on in the text.
            let opens = n == 0 && term.starts_with(word);
            let closes = n + 1 == words.len() && term.ends_with(word);
            let parts = match loose {
                Parts::Inside if opens => Parts::Inside,
                Parts::Inside | Parts::Start if closes => Parts::Start,
                _ => Parts::None,
            };
            add(word, parts);
        }
        if !term.is_empty() {
            checked.push(term);
        }
    }
    (terms, checked)
}

/// Points per score of one term.
#[derive(Clone, Copy)]
struct Weight(f32);
impl Weight {
    /// At least 1. A higher score never gives fewer points, so points of a
    /// bound are a bound of the points.
    #[inline(always)]
    fn points(self, score: f32) -> i32 {
        (score * self.0) as i32 + 1
    }
}
#[derive(Clone, Copy)]
struct Weights {
    whole: Weight,
    part: Weight,
}
impl Weights {
    fn of(&self, part: bool) -> Weight {
        if part { self.part } else { self.whole }
    }
    /// Points of a document read; `None` without the term.
    fn document(&self, score: TermScore) -> Option<i32> {
        if score.0 > 0.0 {
            Some(self.whole.points(score.0))
        } else {
            (score.1 > 0.0).then(|| self.part.points(score.1))
        }
    }
}
/// Weights of terms in `found` of `documents` each.
fn weights(documents: f64, found: &[f64]) -> Vec<Weights> {
    let rare: Vec<f64> = found
        .iter()
        .map(|&n| (1.0 + (documents - n).max(0.0) / (n + 0.5) + 0.5 / (n + 0.5)).ln())
        .collect();
    // The sum of the highest scores stays far from the end of an i32.
    let most: f64 = rare.iter().sum::<f64>() * f64::from(MOST);
    let scale = f64::from(1 << 20).min(f64::from(1 << 30) / most);
    let weight = |rare: f64| Weights {
        whole: Weight((rare * scale) as f32),
        part: Weight((rare * scale) as f32 * PART),
    };
    rare.into_iter().map(weight).collect()
}

struct Entry {
    points: i32,
    /// The run and slot; the number of runs and a place in key order for a
    /// document outside of them.
    run: usize,
    slot: u32,
    key: Option<Arc<Key>>,
}
/// The best documents so far.
struct Top<'a> {
    runs: &'a [super::Run],
    entries: Vec<Entry>,
    most: usize,
    /// The run searched now, and its slots in `entries`. The bits have room
    /// for the largest run so far; those of no entry of this run are 0.
    run: usize,
    inside: Vec<u64>,
    /// The first slot of this run whose key is after the last entry's.
    cut: Option<u32>,
    /// Documents with fewer points are left out for now.
    floor: i32,
    /// A document met the last entry's points while `cut` was not known.
    tied: std::cell::Cell<bool>,
}
impl<'a> Top<'a> {
    fn new(runs: &'a [super::Run], most: usize) -> Self {
        Self {
            runs,
            entries: Vec::new(),
            most,
            run: runs.len(),
            inside: Vec::new(),
            cut: None,
            floor: 0,
            tied: false.into(),
        }
    }
    fn enter(&mut self, run: usize) {
        for e in self.entries.iter().filter(|e| e.run == self.run) {
            if let Some(bits) = self.inside.get_mut(e.slot as usize / 64) {
                *bits &= !(1 << (e.slot % 64));
            }
        }
        self.run = run;
        self.cut = None;
        let slots = self.runs.get(run).map_or(0, |r| r.index.len());
        if self.inside.len() < slots.div_ceil(64) {
            self.inside.resize(slots.div_ceil(64), 0);
        }
        for e in self.entries.iter().filter(|e| e.run == run) {
            if let Some(bits) = self.inside.get_mut(e.slot as usize / 64) {
                *bits |= 1 << (e.slot % 64);
            }
        }
    }
    fn full(&self) -> bool {
        self.entries.len() == self.most
    }
    /// The points of the last entry of a full page, 1 before that.
    fn last(&self) -> i32 {
        if self.full() {
            self.entries[self.most - 1].points
        } else {
            1
        }
    }
    /// The fewest points that may still get in.
    fn need(&self) -> i32 {
        self.last().max(self.floor)
    }
    /// Whether a document of this run at `slot` or after it may get in.
    #[inline(always)]
    fn takes(&self, points: i32, slot: u32) -> bool {
        let need = self.need();
        points > need || points == need && (!self.full() || self.last() < need || self.before(slot))
    }
    fn before(&self, slot: u32) -> bool {
        match self.cut {
            Some(cut) => slot < cut,
            None => {
                self.tied.set(true);
                true
            }
        }
    }
    /// Finds `cut` once it was asked for.
    fn settle(&mut self) -> Result<()> {
        if self.cut.is_some() || !self.tied.replace(false) || !self.full() {
            return Ok(());
        }
        let last = self.most - 1;
        self.cut = Some(if self.entries[last].run == self.run {
            self.entries[last].slot
        } else {
            let key = self.key(last)?;
            self.runs[self.run].index.first_from(&key)?
        });
        Ok(())
    }
    fn key(&mut self, at: usize) -> Result<Arc<Key>> {
        let e = &mut self.entries[at];
        if e.key.is_none() {
            e.key = Some(Arc::new(self.runs[e.run].index.key(e.slot)?));
        }
        e.key
            .clone()
            .ok_or_else(|| Error::Corrupt("missing search key".into()))
    }
    fn holds(&self, slot: u32) -> bool {
        (self.inside.get(slot as usize / 64)).is_some_and(|b| b >> (slot % 64) & 1 == 1)
    }
    /// Adds a document of this run; the higher points count if it is there.
    fn add(&mut self, points: i32, slot: u32, key: Option<Arc<Key>>) -> Result<()> {
        if points < self.need() {
            return Ok(());
        }
        if self.holds(slot) {
            let old = (self.entries.iter()).position(|e| e.run == self.run && e.slot == slot);
            let old = old.ok_or_else(|| Error::Corrupt("search page state".into()))?;
            if self.entries[old].points >= points {
                return Ok(());
            }
            self.entries.remove(old);
        }
        let mut new = Entry {
            points,
            run: self.run,
            slot,
            key,
        };
        let mut lo = self.entries.partition_point(|e| e.points > points);
        let mut hi = self.entries.partition_point(|e| e.points >= points);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let after = if self.entries[mid].run == self.run {
                self.entries[mid].slot > slot
            } else {
                if new.key.is_none() {
                    new.key = Some(Arc::new(self.runs[self.run].index.key(slot)?));
                }
                Some(self.key(mid)?) > new.key
            };
            if after {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        if lo == self.most {
            return Ok(());
        }
        if self.full()
            && let Some(out) = self.entries.pop()
            && out.run == self.run
            && let Some(bits) = self.inside.get_mut(out.slot as usize / 64)
        {
            *bits &= !(1 << (out.slot % 64));
        }
        self.entries.insert(lo, new);
        if let Some(bits) = self.inside.get_mut(slot as usize / 64) {
            *bits |= 1 << (slot % 64);
        }
        self.cut = None;
        Ok(())
    }
}

/// A dictionary run during one search.
struct Run<'a> {
    n: usize,
    index: &'a DiskIndex,
    words: &'a WordIndex,
    terms: &'a [Term],
    found: Vec<TermWords>,
    /// Best scores of the parts of each term, once needed.
    bests: Vec<Option<Vec<u8>>>,
    lengths: Lengths<'a>,
    /// Slots that are hidden or outside the most selective filter; empty
    /// without any.
    mask: Vec<u64>,
    filter: Candidates<'a>,
    check: Option<Verifier<'a>>,
    /// The last error did not come from the dictionary.
    source_failed: bool,
    token: Option<&'a CancelToken>,
    scores: Scores,
}
impl<'a> Run<'a> {
    fn is_masked(mask: &[u64], slot: u32) -> bool {
        (mask.get(slot as usize / 64)).is_some_and(|bits| bits >> (slot % 64) & 1 == 1)
    }
    /// The best score of the term's words, 0 without one.
    fn best(&mut self, term: usize, part: bool) -> Result<f32> {
        if !part {
            return Ok(self.found[term].whole.map_or(0.0, |w| w.best));
        }
        if self.bests[term].is_none() {
            self.bests[term] = Some(self.words.part_bests(&self.found[term])?);
        }
        let bests = self.bests[term].as_deref().unwrap_or_default();
        Ok(crate::segment::counts::bound(
            bests.iter().copied().max().unwrap_or(0),
        ))
    }
    /// The term's lists that `keep` takes, in word order.
    fn lists(
        &mut self,
        term: usize,
        part: bool,
        keep: impl Fn(f32) -> bool,
    ) -> Result<Vec<WordList>> {
        if !part {
            return Ok(self.found[term].whole.into_iter().collect());
        }
        self.best(term, true)?;
        let bests = self.bests[term].as_deref().unwrap_or_default();
        (self.words).part_lists(&self.terms[term].text, &self.found[term], bests, keep)
    }
    fn bytes(&self, term: usize, part: bool) -> u64 {
        if part {
            self.found[term].part_bytes
        } else {
            self.found[term].whole_bytes()
        }
    }
    fn whole(&self, term: usize) -> Result<Option<Postings<'a>>> {
        let words = self.words;
        (self.found[term].whole.as_ref())
            .map(|w| words.open_list(w))
            .transpose()
    }
    /// Filters, and terms that need the document.
    fn accepts(&mut self, slot: u32) -> Result<bool> {
        let answer = match self.filter.included(slot) {
            Ok(true) => self.check.as_mut().map_or(Ok(true), |c| c.one(slot)),
            other => other,
        };
        self.source_failed = answer.is_err();
        answer
    }
    fn offer(&mut self, top: &mut Top, points: i32, slot: u32) -> Result<()> {
        if top.takes(points, slot) && (top.holds(slot) || self.accepts(slot)?) {
            top.add(points, slot, None)?;
        }
        Ok(())
    }
    fn offer_all(&mut self, top: &mut Top, found: &mut Vec<(u32, i32)>) -> Result<()> {
        self.lengths.check()?;
        for (slot, points) in found.drain(..) {
            self.offer(top, points, slot)?;
        }
        top.settle()
    }
}
/// Keeps the candidates (in slot order) that `list` does not have.
#[inline(never)]
fn without(found: &mut Vec<(u32, i32)>, list: &mut Postings) -> Result<()> {
    let mut has = Vec::with_capacity(LIST);
    let (mut i, mut kept) = (0, 0);
    while i < found.len() {
        let b = list.at(found[i].0);
        if b == list.blocks() {
            break;
        }
        let last = list.last(b);
        let end = i + found[i..].partition_point(|x| x.0 <= last);
        list.meet(b, &found[i..end], &mut has)?;
        let mut has = has.iter().map(|x| i + x.0 as usize).peekable();
        for at in i..end {
            if has.next_if_eq(&at).is_none() {
                found[kept] = found[at];
                kept += 1;
            }
        }
        i = end;
    }
    let rest = found.len() - i;
    found.copy_within(i.., kept);
    found.truncate(kept + rest);
    Ok(())
}
fn best_first(lists: &mut [WordList]) {
    lists.sort_unstable_by(|a, b| b.best.total_cmp(&a.best).then(b.bytes().cmp(&a.bytes())));
}
/// Splits off the short lists, in word order: many are read together. The
/// others are left best first.
fn split_short(lists: &mut Vec<WordList>) -> Vec<WordList> {
    let mut short = Vec::new();
    if lists.iter().filter(|l| l.is_short()).count() >= 8 {
        short.extend(lists.iter().copied().filter(WordList::is_short));
        lists.retain(|l| !l.is_short());
    }
    best_first(lists);
    short
}

impl Database {
    pub(super) fn search_relevance(&self, q: &Query, token: Option<&CancelToken>) -> Result<Page> {
        super::first::validate(q, SearchExecution::default(), false)?;
        let (terms, checked) = terms_of(q);
        if terms.is_empty() {
            // Nothing to score by: every match is equal.
            let by_key = Query {
                sort: Sort::Key,
                ..q.clone()
            };
            return self.search_routed_once(&by_key, token);
        }
        let exact = match q.count {
            Count::Fast => None,
            Count::Exact => {
                let count = Query {
                    sort: Sort::Key,
                    offset: 0,
                    limit: 1,
                    hits: crate::Hits::Keys,
                    ..q.clone()
                };
                Some(self.search_exact(&count, token)?.total)
            }
        };
        let _reader = self.maintenance_activity.read();
        self.first_ready(token)?;
        let most = q.offset + q.limit;
        let mut top = Top::new(&self.runs, most);
        self.relevance_top(q, &terms, &checked, &mut top, token, false)?;
        let total = exact.unwrap_or(if top.full() {
            MatchTotal::AtLeast(most)
        } else {
            MatchTotal::Exact(top.entries.len())
        });
        // Documents of one run next to each other: they share a dictionary.
        let entries = top.entries.get(q.offset..).unwrap_or_default();
        let mut order: Vec<usize> = (0..entries.len()).collect();
        order.sort_unstable_by_key(|&n| (entries[n].run, entries[n].slot));
        let (hits, _) = super::ahead::side_by_side(&order, |&n| {
            let e = &entries[n];
            crate::cancel::check(token)?;
            let index = match (self.runs.get(e.run), &e.key) {
                (Some(run), _) => &run.index,
                (None, Some(key)) => return self.hit_at(q.hits, key, None),
                (None, None) => return Err(Error::Corrupt("missing search key".into())),
            };
            Ok(match q.hits {
                // The document says its key.
                crate::Hits::Full => index.read_selected_document(e.slot)?.into(),
                crate::Hits::Keys => {
                    let (key, version) = index.identity(e.slot)?;
                    crate::Hit {
                        key,
                        version,
                        document: None,
                    }
                }
            })
        });
        let mut hits: Vec<_> = order.into_iter().zip(hits).collect();
        hits.sort_unstable_by_key(|x| x.0);
        let hits = (hits.into_iter().map(|x| x.1)).collect::<Result<Vec<_>>>()?;
        Ok(Page {
            damaged_skipped: 0,
            total,
            sequence: self.sequence,
            hits,
        })
    }
    /// `every`: score every match, for tests of the shortcuts.
    fn relevance_top(
        &self,
        q: &Query,
        terms: &[Term],
        checked: &[String],
        top: &mut Top,
        token: Option<&CancelToken>,
        every: bool,
    ) -> Result<Vec<Weights>> {
        // The lists answer the text, but for the terms to check.
        let filters = Query {
            text: String::new(),
            limit: 1,
            offset: 0,
            ..q.clone()
        };
        let check = (!checked.is_empty()).then(|| Query {
            text: checked.join(" "),
            ..filters.clone()
        });
        let mut documents = 0u64;
        let mut dictionaries = Vec::new();
        let (looked_up, slow) = super::ahead::side_by_side(&self.runs, |run| {
            let words = run.index.word_index()?;
            Some(crate::cancel::check(token).and_then(|()| {
                let mut decoded = Default::default();
                let found =
                    (terms.iter()).map(|t| words.term_words(&t.text, t.parts, &mut decoded));
                found.collect::<Result<Vec<TermWords>>>()
            }))
        });
        for (n, (run, found)) in self.runs.iter().zip(looked_up).enumerate() {
            crate::cancel::check(token)?;
            let (Some(words), Some(found)) = (run.index.word_index(), found) else {
                continue;
            };
            documents += words.slots();
            let found = run
                .index
                .cache_result(crate::segment::DAMAGED_WORDS, found)?;
            dictionaries.push((n, words, found));
        }
        // Without its whole word anywhere, a term's weight comes from the parts.
        // From the disk all is looked up now, side by side.
        let absent = |t: usize| dictionaries.iter().all(|d| d.2[t].documents == 0);
        let absent: Vec<bool> = (0..terms.len()).map(absent).collect();
        let all = (dictionaries.iter_mut())
            .map(|(n, words, found)| (&*self.runs[*n].index, *words, found))
            .collect();
        read_inside(terms, |t| slow || absent[t], all, token)?;
        if slow {
            // What the tiers below read first, run by run. They read it again
            // and report what is wrong with it.
            super::ahead::side_by_side(&dictionaries, |(_, words, found)| {
                if crate::cancel::check(token).is_ok() && found.iter().all(TermWords::any) {
                    let _ = words.read_ahead(found);
                }
            });
        }
        let holders: Vec<f64> = (0..terms.len())
            .map(|t| {
                let whole: u64 = dictionaries
                    .iter()
                    .map(|d| u64::from(d.2[t].documents))
                    .sum();
                if whole > 0 {
                    return whole as f64;
                }
                // Close enough: about a byte for each document of a word.
                let parts: u64 = dictionaries.iter().map(|d| d.2[t].part_bytes).sum();
                parts.min(documents / 2) as f64
            })
            .collect();
        let weights = weights(documents as f64, &holders);
        let names: Vec<(&str, Parts)> = terms.iter().map(|t| (t.text.as_str(), t.parts)).collect();
        let score = |document: &crate::Document| -> Result<i32> {
            let title = crate::index::fold(&document.title);
            let text = crate::index::fold_body(&document.text);
            let mut points = 0;
            for (score, w) in document_scores(&title, &text, &names)
                .into_iter()
                .zip(&weights)
            {
                points += w
                    .document(score)
                    .ok_or_else(|| Error::Corrupt("matching document without a term".into()))?;
            }
            Ok(points)
        };
        let mut delta = self.first_delta(q, token, None)?;
        delta.sort_unstable();
        top.enter(self.runs.len());
        for (at, key) in delta.into_iter().enumerate() {
            crate::cancel::check(token)?;
            let stored = self
                .get(&key)?
                .ok_or_else(|| Error::Corrupt("missing delta hit".into()))?;
            top.add(score(&stored.document)?, at as u32, Some(key))?;
        }
        for (n, run) in self.runs.iter().enumerate() {
            if dictionaries.iter().any(|d| d.0 == n) {
                continue;
            }
            top.enter(n);
            let mut budget = 512 * 1024;
            let index = &run.index;
            let mask = self.first_mask(n)?;
            let mut cursor = Candidates::new_cancellable(index, q, &mask, &mut budget, token)?;
            cursor.prepare_pages(&mut budget);
            let mut verifier =
                Verifier::new_cancellable(index, q, SearchExecution::default(), token)?;
            while let Some(slot) = cursor.next()? {
                let matched = verifier.one(slot)?;
                if matched {
                    let stored = index.read_selected_document(slot)?;
                    top.add(score(&stored.document)?, slot, None)?;
                }
                cursor.verified(matched)?;
            }
        }

        let mut runs = Vec::new();
        for (n, words, found) in dictionaries {
            if !found.iter().all(TermWords::any) {
                continue;
            }
            let index = &self.runs[n].index;
            let mut budget = 512 * 1024;
            let mut filter = Candidates::new_probe(index, &filters, &[], &mut budget, token)?;
            filter.prepare_pages(&mut budget);
            let mut mask = if self.hides_nothing(n)? {
                Vec::new()
            } else {
                self.first_mask(n)?
            };
            if filter.bits().is_some() {
                mask.resize(index.len().div_ceil(64), 0);
                filter.restrict(&mut mask);
            }
            let check = (check.as_ref())
                .map(|q| Verifier::new_cancellable(index, q, SearchExecution::default(), token))
                .transpose()?;
            runs.push(Run {
                n,
                index,
                words,
                terms,
                bests: found.iter().map(|_| None).collect(),
                found,
                lengths: words.document_lengths(),
                mask,
                filter,
                check,
                source_failed: false,
                token,
                scores: Scores::new(),
            });
        }
        // The best score of each whole word. That of parts is not known without
        // looking them up.
        let whole: Vec<f32> = (0..terms.len())
            .map(|t| runs.iter().filter_map(move |r| r.found[t].whole))
            .map(|words| words.map(|w| w.best).fold(0.0, f32::max))
            .collect();
        let mut room = Room::default();
        let mut each = |runs: &mut Vec<Run>, tier: Tier, top: &mut Top| -> Result<()> {
            let parts = |t: usize| match tier {
                Tier::Every(_) => true,
                Tier::One(part) => part,
                Tier::Parts(tier) => tier >> t & 1 == 1,
            };
            let all = (runs.iter_mut())
                .map(|r| (r.index, r.words, &mut r.found))
                .collect();
            read_inside(terms, parts, all, token)?;
            for r in runs.iter_mut() {
                crate::cancel::check(token)?;
                top.enter(r.n);
                let done = match tier {
                    Tier::Every(rest) => all_words(r, &weights, top, &mut room, rest),
                    Tier::One(part) => one(r, part, weights[0].of(part), top),
                    Tier::Parts(0) => whole_words(r, &weights, top),
                    Tier::Parts(tier) => together(r, tier, &weights, top, &mut room),
                };
                if !r.source_failed {
                    r.index.cache_result(crate::segment::DAMAGED_WORDS, done)?;
                } else {
                    done?;
                }
            }
            Ok(())
        };
        if every {
            each(&mut runs, Tier::Every(false), top)?;
        } else if terms.len() == 1 {
            each(&mut runs, Tier::One(false), top)?;
            if terms[0].parts != Parts::None && weights[0].part.points(MOST) >= top.need() {
                each(&mut runs, Tier::One(true), top)?;
            }
        } else if terms.len() > TIERED {
            each(&mut runs, Tier::Parts(0), top)?;
            each(&mut runs, Tier::Every(true), top)?;
        } else {
            // Bit t of a tier: term t by its parts.
            let most = |tier: usize, part: &[f32]| -> i32 {
                let points = |(t, w): (usize, &Weights)| match tier >> t & 1 == 1 {
                    true => w.part.points(part[t]),
                    false => w.whole.points(whole[t]),
                };
                weights.iter().enumerate().map(points).sum()
            };
            let any = vec![MOST; terms.len()];
            let loose = |tier: usize| {
                (0..terms.len()).all(|t| tier >> t & 1 == 0 || terms[t].parts != Parts::None)
            };
            let mut tiers: Vec<usize> = (0..1 << terms.len()).filter(|&t| loose(t)).collect();
            tiers.sort_by_key(|&t| Reverse(most(t, &any)));
            let mut searched = false;
            for &tier in &tiers {
                if most(tier, &any) < top.need() {
                    break;
                }
                // Without a full page nothing is left out, and each list would
                // be read for several tiers; more than two terms have so many
                // that this is dearer with a full one too.
                if tier != 0 && (terms.len() > 2 || !top.full()) {
                    let all = (runs.iter_mut())
                        .map(|r| (r.index, r.words, &mut r.found))
                        .collect();
                    read_inside(terms, |_| true, all, token)?;
                    if broad(terms, &runs) {
                        // Documents with fewer points than most of the page
                        // are likely to have are left out at first, with most
                        // lists. If the others fill the page, that is all.
                        let mut part = vec![0f32; terms.len()];
                        for r in &mut runs {
                            for (t, part) in part.iter_mut().enumerate() {
                                let best = r.best(t, true);
                                let best =
                                    (r.index).cache_result(crate::segment::DAMAGED_WORDS, best)?;
                                *part = part.max(best);
                            }
                        }
                        let loosest = tiers.iter().fold(0, |all, tier| all | tier);
                        let floor = (f64::from(most(loosest, &part)) * FIRST) as i32;
                        top.floor = floor;
                        for &tier in &tiers {
                            if (tier != 0 || !searched) && most(tier, &part) >= top.need() {
                                each(&mut runs, Tier::Parts(tier), top)?;
                            }
                        }
                        top.floor = 0;
                        if top.full() && top.last() >= floor {
                            break;
                        }
                    }
                    each(&mut runs, Tier::Every(searched), top)?;
                    break;
                }
                each(&mut runs, Tier::Parts(tier), top)?;
                searched |= tier == 0;
            }
        }
        Ok(weights)
    }
}
/// Whether so many words hold each term that a first search for the documents
/// with many points alone pays.
fn broad(terms: &[Term], runs: &[Run]) -> bool {
    #[cfg(test)]
    if let Some(broad) = tests::BROAD.get() {
        return broad;
    }
    let bytes = |t| -> u64 {
        let bytes = |r: &Run| r.bytes(t, true) + r.bytes(t, false);
        runs.iter().map(bytes).sum()
    };
    let least = match terms.len() {
        2 => 1000,
        3 => 30_000,
        _ => return false,
    };
    (0..terms.len()).all(|t| bytes(t) >= least)
}
#[derive(Clone, Copy)]
enum Tier {
    /// Everything at once; true: but for the documents with the whole word of
    /// every term, which were searched.
    Every(bool),
    /// The one term, by its word or by its parts.
    One(bool),
    Parts(usize),
}

#[inline(never)]
fn one(r: &mut Run, part: bool, w: Weight, top: &mut Top) -> Result<()> {
    if r.best(0, part)? == 0.0 {
        return Ok(());
    }
    let need = top.need();
    let mut lists = r.lists(0, part, |best| w.points(best) >= need)?;
    best_first(&mut lists);
    let mut hits: Vec<(u32, i32)> = Vec::new();
    for list in lists {
        if w.points(list.best) < top.need() {
            break;
        }
        crate::cancel::check(r.token)?;
        let mut postings = r.words.open_list(&list)?;
        for b in 0..postings.blocks() {
            if !top.takes(w.points(postings.best(b)), postings.from(b)) {
                continue;
            }
            crate::cancel::check(r.token)?;
            let (lengths, mask, scores) = (&mut r.lengths, &r.mask, r.scores);
            postings.block(b, |s, code| {
                let points = w.points(scores.of(lengths.of(s), code));
                if top.takes(points, s) && !Run::is_masked(mask, s) {
                    hits.push((s, points));
                }
            })?;
            if part
                && !hits.is_empty()
                && let Some(mut whole) = r.whole(0)?
            {
                without(&mut hits, &mut whole)?;
            }
            r.offer_all(top, &mut hits)?;
        }
    }
    Ok(())
}

/// Candidates of one run, in slot order, with a place for each.
#[derive(Default)]
struct Room {
    bits: Vec<u64>,
    /// Candidates before each word of `bits`.
    before: Vec<u32>,
    points: Vec<i32>,
    /// Points with the next term, 0 without it.
    now: Vec<i32>,
    /// The most points in each `LIST` slots.
    near: Vec<i32>,
    /// Room for one number of every slot, of use where `bits` has it.
    least: Vec<u32>,
}
impl Room {
    fn set(&mut self, slots: usize, found: impl ExactSizeIterator<Item = (u32, i32)>) {
        self.bits.clear();
        self.bits.resize(slots.div_ceil(64), 0);
        self.near.clear();
        self.near.resize(slots.div_ceil(LIST), 0);
        self.points.clear();
        self.now.clear();
        self.now.resize(found.len(), 0);
        for (slot, points) in found {
            let s = slot as usize;
            self.bits[s / 64] |= 1 << (s % 64);
            self.points.push(points);
            self.near[s / LIST] = self.near[s / LIST].max(points);
        }
        self.before.clear();
        let mut before = 0;
        for bits in &self.bits {
            self.before.push(before);
            before += bits.count_ones();
        }
    }
    fn has(&self, slot: u32) -> bool {
        self.bits[slot as usize / 64] >> (slot % 64) & 1 == 1
    }
    /// The place of a candidate.
    fn at(&self, slot: u32) -> usize {
        let word = slot as usize / 64;
        let below = self.bits[word] & ((1 << (slot % 64)) - 1);
        (self.before[word] + below.count_ones()) as usize
    }
}

/// The documents that have every term in the form the tier says.
fn together(
    r: &mut Run,
    tier: usize,
    weights: &[Weights],
    top: &mut Top,
    room: &mut Room,
) -> Result<()> {
    let part = |t: usize| tier >> t & 1 == 1;
    let n = weights.len();
    let weights: Vec<Weight> = (0..n).map(|t| weights[t].of(part(t))).collect();
    let mut best = vec![0; n];
    for t in 0..n {
        let score = r.best(t, part(t))?;
        if score == 0.0 {
            return Ok(());
        }
        best[t] = weights[t].points(score);
    }
    let all: i32 = best.iter().sum();
    if all < top.need() {
        return Ok(());
    }
    // The term with the fewest bytes first.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&t| r.bytes(t, part(t)));
    let t = order.remove(0);
    let rest = all - best[t];
    let mut others = Vec::new();
    for &t in &order {
        if !part(t)
            && let Some(list) = r.whole(t)?
        {
            others.push((weights[t], best[t], list));
        }
    }
    let mut found = first(r, t, part(t), weights[t], rest, &mut others, top)?;
    drop(others);
    for t in (0..n).filter(|&t| part(t)) {
        if !found.is_empty()
            && let Some(mut whole) = r.whole(t)?
        {
            without(&mut found, &mut whole)?;
        }
    }
    let plan = Plan {
        order,
        tier,
        weights,
        best,
        rest,
    };
    let budget: u64 = (plan.order.iter().filter(|t| part(**t)))
        .map(|&t| read_budget(r.terms[t].parts, r.bytes(t, true)))
        .sum();
    read(r, &plan, budget, &mut found, top)?;
    if found.is_empty() {
        return Ok(());
    }
    narrow(r, plan, found, top, room)
}
/// What is left of a tier once the first term is read.
struct Plan {
    order: Vec<usize>,
    tier: usize,
    weights: Vec<Weight>,
    /// The most points of each term, and of those in `order` together.
    best: Vec<i32>,
    rest: i32,
}

/// Every term by its whole word: the rarest list's blocks from the best bound
/// down, each with the blocks of the other lists over the same documents.
#[inline(never)]
fn whole_words(r: &mut Run, weights: &[Weights], top: &mut Top) -> Result<()> {
    let mut order: Vec<usize> = (0..weights.len()).collect();
    order.sort_by_key(|&t| r.bytes(t, false));
    let mut lists = Vec::with_capacity(order.len());
    for t in order {
        let Some(list) = r.whole(t)? else {
            return Ok(());
        };
        let w = weights[t].whole;
        lists.push((w, w.points(r.best(t, false)?), list));
    }
    let Some(((w, _, first), others)) = lists.split_first_mut() else {
        return Ok(());
    };
    let w = *w;
    let mut blocks: Vec<(i32, u32)> = Vec::with_capacity(first.blocks());
    // Most points of each other list over each block of the first. Blocks go
    // up with the slots: a place in each other list goes along.
    let mut near: Vec<i32> = Vec::with_capacity(first.blocks() * others.len());
    let mut at = vec![0usize; others.len()];
    for b in 0..first.blocks() {
        let (from, to) = (first.from(b), first.last(b));
        let mut bound = w.points(first.best(b));
        let mut none = false;
        for (at, (w, _, o)) in at.iter_mut().zip(&*others) {
            while *at < o.blocks() && o.last(*at) < from {
                *at += 1;
            }
            let points = over(o, *at, to).map_or(0, |best| w.points(best));
            none |= points == 0;
            bound += points;
            near.push(points);
        }
        if !none && top.takes(bound, from) {
            blocks.push((bound, b as u32));
        }
    }
    top.settle()?;
    blocks.sort_unstable_by_key(|&(bound, b)| (Reverse(bound), b));
    first.hold(blocks.len())?;
    for (_, _, o) in others.iter_mut() {
        let share = o.blocks() * blocks.len() / first.blocks();
        o.hold(share.min(blocks.len()))?;
    }
    let mut hits: Vec<(u32, i32)> = Vec::with_capacity(LIST);
    let mut both: Vec<(u32, u8)> = Vec::with_capacity(LIST);
    for (bound, b) in blocks {
        let b = b as usize;
        if !top.takes(bound, first.from(b)) {
            // Those after it have fewer points, or as many and later slots.
            break;
        }
        crate::cancel::check(r.token)?;
        let near: i32 = near[b * others.len()..][..others.len()].iter().sum();
        let (lengths, mask, scores) = (&mut r.lengths, &r.mask, r.scores);
        first.block(b, |s, code| {
            let points = w.points(scores.of(lengths.of(s), code));
            if top.takes(points + near, s) && !Run::is_masked(mask, s) {
                hits.push((s, points));
            }
        })?;
        let mut rest: i32 = others.iter().map(|o| o.1).sum();
        for (w, best, o) in others.iter_mut() {
            // What the lists after this one can still add.
            rest -= *best;
            let (mut i, mut kept) = (0, 0);
            while i < hits.len() {
                let k = o.at(hits[i].0);
                if k == o.blocks() {
                    break;
                }
                let last = o.last(k);
                let end = i + hits[i..].partition_point(|h| h.0 <= last);
                let high = hits[i..end].iter().map(|h| h.1).max().unwrap_or(0);
                if !top.takes(high + w.points(o.best(k)) + rest, hits[i].0) {
                    i = end;
                    continue;
                }
                o.meet(k, &hits[i..end], &mut both)?;
                for &(at, code) in &both {
                    let (s, points) = hits[i + at as usize];
                    hits[kept] = (s, points + w.points(scores.of(lengths.of(s), code)));
                    kept += 1;
                }
                i = end;
            }
            hits.truncate(kept);
        }
        r.offer_all(top, &mut hits)?;
    }
    Ok(())
}
/// The best score of `list` from block `at` through slot `to`.
fn over(list: &Postings, at: usize, to: u32) -> Option<f32> {
    let mut best: Option<f32> = None;
    for b in at..list.blocks() {
        if list.from(b) > to {
            break;
        }
        best = Some(best.unwrap_or(0.0).max(list.best(b)));
    }
    best
}

/// Documents of the first term that can still get in, in slot order.
#[inline(never)]
fn first(
    r: &mut Run,
    term: usize,
    part: bool,
    w: Weight,
    rest: i32,
    others: &mut [(Weight, i32, Postings)],
    top: &Top,
) -> Result<Vec<(u32, i32)>> {
    let need = top.need() - rest;
    let mut lists = r.lists(term, part, |best| w.points(best) >= need)?;
    let short = split_short(&mut lists);
    let bytes: u64 = lists.iter().chain(&short).map(WordList::bytes).sum();
    let mut found = Gathered::new(r.lengths.len(), bytes, lists.len() + short.len() > 1);
    let (lengths, mask, scores) = (&mut r.lengths, &r.mask, r.scores);
    let mut hit = |s: u32, code: u8| {
        let points = w.points(scores.of(lengths.of(s), code));
        if points >= need && !Run::is_masked(mask, s) {
            found.add(s, points);
        }
    };
    for list in lists {
        let mut postings = r.words.open_list(&list)?;
        for b in 0..postings.blocks() {
            crate::cancel::check(r.token)?;
            if postings.blocks() > 1 {
                // Whole words of other terms rule out blocks of this list.
                let (from, to) = (postings.from(b), postings.last(b));
                let mut bound = w.points(postings.best(b)) + rest;
                let mut none = false;
                for (w, best, o) in &*others {
                    match over(o, o.at(from), to) {
                        Some(score) => bound += w.points(score) - best,
                        None => none = true,
                    }
                }
                if none || bound < top.need() {
                    continue;
                }
            }
            postings.block(b, &mut hit)?;
        }
    }
    let mut reader = ShortLists::default();
    for (n, list) in short.iter().enumerate() {
        if n.is_multiple_of(64) {
            crate::cancel::check(r.token)?;
        }
        reader.read(r.words, list, |_| true, &mut hit)?;
    }
    r.lengths.check()?;
    Ok(found.finish())
}
/// The most points of each document, as pairs or as one place per slot,
/// whichever takes less memory.
enum Gathered {
    Pairs(Vec<(u32, i32)>, bool),
    Slots(Vec<i32>),
}
impl Gathered {
    /// `records` at most are added, `mixed` when not in slot order.
    fn new(slots: usize, records: u64, mixed: bool) -> Self {
        if mixed && records > slots as u64 / 2 {
            Self::Slots(vec![0; slots])
        } else {
            Self::Pairs(Vec::new(), mixed)
        }
    }
    #[inline(always)]
    fn add(&mut self, slot: u32, points: i32) {
        match self {
            Self::Pairs(pairs, _) => pairs.push((slot, points)),
            Self::Slots(all) => {
                let old = &mut all[slot as usize];
                *old = points.max(*old);
            }
        }
    }
    fn finish(self) -> Vec<(u32, i32)> {
        match self {
            Self::Pairs(pairs, false) => pairs,
            Self::Pairs(mut pairs, true) => {
                pairs.sort_unstable_by_key(|&(s, p)| (s, Reverse(p)));
                pairs.dedup_by_key(|x| x.0);
                pairs
            }
            Self::Slots(all) => (0..).zip(all).filter(|x| x.1 > 0).collect(),
        }
    }
}

/// Scores the best candidates by their own text, for no more than `budget`
/// bytes of the other terms' lists. Leaves those that can still get in.
#[inline(never)]
fn read(
    r: &mut Run,
    plan: &Plan,
    mut budget: u64,
    found: &mut Vec<(u32, i32)>,
    top: &mut Top,
) -> Result<()> {
    if budget < DOCUMENT_COST || found.is_empty() {
        return Ok(());
    }
    found.sort_unstable_by_key(|&(s, p)| (Reverse(p), s));
    let names: Vec<(&str, Parts)> = (plan.order.iter())
        .map(|&t| (r.terms[t].text.as_str(), r.terms[t].parts))
        .collect();
    let mut left = Vec::new();
    for (slot, mut points) in found.drain(..) {
        if points + plan.rest < top.need() {
            break;
        }
        let words = crate::segment::counts::document_words(r.lengths.of(slot));
        let cost = DOCUMENT_COST + WORD_COST * u64::from(words);
        // Counts of a text indexed in pieces may be a step off in the lists.
        if cost > budget || words as usize > crate::index::WORD_PIECE / 4 {
            left.push((slot, points));
            continue;
        }
        crate::cancel::check(r.token)?;
        if !r.accepts(slot)? {
            continue;
        }
        budget -= cost;
        let document = r.lengths.of(slot);
        let scores = r.index.with_text(slot, |title, text| {
            (text.len() <= crate::index::WORD_PIECE).then(|| {
                let title = crate::index::fold(title);
                let text = crate::index::fold_body(text);
                text_scores(document, &title, &text, &names)
            })
        });
        r.source_failed = scores.is_err();
        let Some(scores) = scores? else {
            left.push((slot, points));
            continue;
        };
        let mut all = true;
        for (&t, score) in plan.order.iter().zip(scores) {
            let part = plan.tier >> t & 1 == 1;
            // The whole word puts a document in another tier.
            let score = if part && score.0 > 0.0 {
                0.0
            } else if part {
                score.1
            } else {
                score.0
            };
            all &= score > 0.0;
            points += plan.weights[t].points(score);
        }
        if all {
            top.add(points, slot, None)?;
        }
    }
    r.lengths.check()?;
    left.retain(|x| x.1 + plan.rest >= top.need());
    left.sort_unstable_by_key(|x| x.0);
    *found = left;
    Ok(())
}

/// The other terms, one after another, over the candidates.
#[inline(never)]
fn narrow(
    r: &mut Run,
    plan: Plan,
    mut found: Vec<(u32, i32)>,
    top: &mut Top,
    room: &mut Room,
) -> Result<()> {
    let mut rest = plan.rest;
    let steps = plan.order.len();
    let mut ready: Vec<(u32, i32)> = Vec::new();
    for (step, &t) in plan.order.iter().enumerate() {
        rest -= plan.best[t];
        let w = plan.weights[t];
        let last = step + 1 == steps;
        room.set(r.lengths.len(), found.iter().copied());
        let high = found.iter().map(|x| x.1).max().unwrap_or(0);
        let need = top.need() - rest - high;
        let mut lists = r.lists(t, plan.tier >> t & 1 == 1, |best| w.points(best) >= need)?;
        let short = split_short(&mut lists);
        for list in lists {
            if high + w.points(list.best) + rest < top.need() {
                break;
            }
            let mut postings = r.words.open_list(&list)?;
            for b in 0..postings.blocks() {
                crate::cancel::check(r.token)?;
                if postings.blocks() > 1 {
                    let (from, to) = (postings.from(b) as usize, postings.last(b) as usize);
                    let near = &room.near[from / LIST..=to / LIST];
                    let most = near.iter().copied().max().unwrap_or(0);
                    if most == 0 || most + w.points(postings.best(b)) + rest < top.need() {
                        continue;
                    }
                }
                let (lengths, scores) = (&mut r.lengths, r.scores);
                // `keep` and `each` both look at the candidates.
                let shared = std::cell::RefCell::new(&mut *room);
                let keep = |s: u32| shared.borrow().has(s);
                postings.block_of(b, keep, |s, code| {
                    let points = w.points(scores.of(lengths.of(s), code));
                    shared.borrow_mut().hit(s, points, last, top, &mut ready);
                })?;
                r.offer_all(top, &mut ready)?;
            }
        }
        let mut reader = ShortLists::default();
        for (n, list) in short.iter().enumerate() {
            if n.is_multiple_of(64) {
                crate::cancel::check(r.token)?;
            }
            let need = top.need() - rest - w.points(list.best);
            if high < need {
                continue;
            }
            let (lengths, scores) = (&mut r.lengths, r.scores);
            // `keep` and `each` both look at the candidates.
            let shared = std::cell::RefCell::new(&mut *room);
            let keep = |s: u32| {
                let room = shared.borrow();
                room.has(s) && room.points[room.at(s)] >= need
            };
            reader.read(r.words, list, keep, |s, code| {
                let points = w.points(scores.of(lengths.of(s), code));
                shared.borrow_mut().hit(s, points, last, top, &mut ready);
            })?;
            r.offer_all(top, &mut ready)?;
        }
        if last {
            return Ok(());
        }
        let need = top.need() - rest;
        let mut now = room.now.iter();
        found.retain_mut(|x| {
            x.1 = now.next().copied().unwrap_or(0);
            x.1 > 0 && x.1 >= need
        });
        if found.is_empty() {
            return Ok(());
        }
    }
    Ok(())
}
impl Room {
    /// A candidate that has the next term.
    #[inline(always)]
    fn hit(&mut self, slot: u32, points: i32, last: bool, top: &Top, ready: &mut Vec<(u32, i32)>) {
        let at = self.at(slot);
        let points = self.points[at] + points;
        if !last {
            self.now[at] = self.now[at].max(points);
        } else if top.takes(points, slot) {
            ready.push((slot, points));
        }
    }
}

/// A document with the terms so far.
struct Found {
    slot: u32,
    points: i32,
    /// It has a term by a part only.
    part: bool,
}

/// Every form of every term at once, for more terms than tiers are made of:
/// the documents of the rarest term, then the others over those. `searched`:
/// a document with every whole word is in the page or does not get in.
fn all_words(
    r: &mut Run,
    weights: &[Weights],
    top: &mut Top,
    room: &mut Room,
    searched: bool,
) -> Result<()> {
    let n = weights.len();
    let mut best = vec![0; n];
    // What a document has less at least with a part of the term.
    let mut loss = vec![0; n];
    for t in 0..n {
        let (whole, part) = (r.best(t, false)?, r.best(t, true)?);
        let whole = if whole > 0.0 {
            weights[t].whole.points(whole)
        } else {
            0
        };
        let part = if part > 0.0 {
            weights[t].part.points(part)
        } else {
            0
        };
        best[t] = whole.max(part);
        if best[t] == 0 {
            return Ok(());
        }
        if searched {
            loss[t] = if part > 0 {
                best[t] - part
            } else {
                i32::MAX / 2
            };
        }
    }
    let mut rest: i32 = best.iter().sum();
    let least = |terms: &[usize]| terms.iter().map(|&t| loss[t]).min();
    // A document with whole words so far needs a part of one of `terms`.
    let whole_need = |need: i32, terms: &[usize]| match least(terms) {
        Some(loss) => need.saturating_add(loss),
        None if searched => i32::MAX,
        None => need,
    };
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&t| r.bytes(t, false) + r.bytes(t, true));
    if rest < whole_need(top.need(), &order) {
        return Ok(());
    }
    let t = order.remove(0);
    rest -= best[t];
    let need = top.need() - rest;
    let mut found = every_document(r, t, weights[t], whole_need(need, &order), need, room)?;
    for (at, &t) in order.iter().enumerate() {
        if found.is_empty() {
            return Ok(());
        }
        rest -= best[t];
        let adds = every_form(r, t, weights[t], rest, &found, top, room)?;
        let need = top.need() - rest;
        let whole_need = whole_need(need, &order[at + 1..]);
        let mut adds = adds.into_iter();
        found.retain_mut(|x| {
            // Below 0 by a part, 0 without the term.
            let add = adds.next().unwrap_or(0);
            x.points += add.abs();
            x.part |= add < 0;
            add != 0 && x.points >= if x.part { need } else { whole_need }
        });
    }
    found.sort_unstable_by_key(|x| (Reverse(x.points), x.slot));
    for (at, Found { slot, points, .. }) in found.into_iter().enumerate() {
        if at.is_multiple_of(64) {
            crate::cancel::check(r.token)?;
            top.settle()?;
        }
        if !top.takes(points, slot) {
            break;
        }
        r.offer(top, points, slot)?;
    }
    Ok(())
}
/// Every document of the term in slot order, with the points of its whole
/// word or else the most of its parts. Those with less than `whole_need` points
/// by the word, or `need` by a part, are left out.
fn every_document(
    r: &mut Run,
    term: usize,
    weights: Weights,
    whole_need: i32,
    need: i32,
    room: &mut Room,
) -> Result<Vec<Found>> {
    // The least is wanted: the whole word first, then most points.
    const PART_BIT: u32 = 1 << 31;
    let slots = r.lengths.len();
    // A list has a byte or more for each document. Few are sorted: room for
    // every slot of a run takes longer to get.
    let few = r.bytes(term, false) + r.bytes(term, true) < slots as u64 / 16;
    #[cfg(test)]
    let few = tests::SORTED.get().unwrap_or(few);
    let mut pairs: Vec<u64> = Vec::new();
    let Room { bits, least, .. } = room;
    bits.clear();
    if !few {
        bits.resize(slots.div_ceil(64), 0);
        if least.len() < slots {
            least.resize(slots, 0);
        }
    }
    for part in [true, false] {
        let w = weights.of(part);
        // A document whose whole word has too few points still needs its place:
        // parts of the term do not count for it.
        let skip = if part { need } else { i32::MIN };
        let mut lists = r.lists(term, part, |best| w.points(best) >= need)?;
        let short = split_short(&mut lists);
        let (lengths, mask, scores) = (&mut r.lengths, &r.mask, r.scores);
        let mut each = |s: u32, code: u8| {
            if !Run::is_masked(mask, s) {
                let points = w.points(scores.of(lengths.of(s), code));
                if points < skip {
                    return;
                }
                let low = i32::MAX as u32 - points as u32;
                let low = low | if part { PART_BIT } else { 0 };
                if few {
                    pairs.push(u64::from(s) << 32 | u64::from(low));
                    return;
                }
                let (word, bit) = (&mut bits[s as usize / 64], 1 << (s % 64));
                let least = &mut least[s as usize];
                *least = if *word & bit == 0 {
                    low
                } else {
                    (*least).min(low)
                };
                *word |= bit;
            }
        };
        for list in lists {
            let mut postings = r.words.open_list(&list)?;
            for b in 0..postings.blocks() {
                crate::cancel::check(r.token)?;
                if w.points(postings.best(b)) >= skip {
                    postings.block(b, &mut each)?;
                }
            }
        }
        let mut reader = ShortLists::default();
        for (n, list) in short.iter().enumerate() {
            if n.is_multiple_of(64) {
                crate::cancel::check(r.token)?;
            }
            reader.read(r.words, list, |_| true, &mut each)?;
        }
    }
    r.lengths.check()?;
    let mut found: Vec<Found> = Vec::new();
    let mut add = |slot: u32, least: u32| {
        let points = i32::MAX - (least & (PART_BIT - 1)) as i32;
        let part = least & PART_BIT != 0;
        if points >= if part { need } else { whole_need } {
            found.push(Found { slot, points, part });
        }
    };
    pairs.sort_unstable();
    pairs.dedup_by_key(|x| *x >> 32);
    for pair in pairs {
        add((pair >> 32) as u32, pair as u32);
    }
    for (n, &word) in bits.iter().enumerate() {
        let mut word = word;
        while word != 0 {
            let s = n * 64 + word.trailing_zeros() as usize;
            add(s as u32, least[s]);
            word &= word - 1;
        }
    }
    Ok(found)
}
/// The term's points of each candidate: those of its whole word, or else the
/// most of its parts, below 0; 0 without the term. Parts are left out where
/// they cannot bring a document into the page; `rest` is what the terms after
/// this add.
fn every_form(
    r: &mut Run,
    term: usize,
    weights: Weights,
    rest: i32,
    found: &[Found],
    top: &Top,
    room: &mut Room,
) -> Result<Vec<i32>> {
    let mut adds = vec![0; found.len()];
    if let Some(mut whole) = r.whole(term)? {
        let mut both = Vec::with_capacity(LIST);
        let found: Vec<(u32, i32)> = found.iter().map(|x| (x.slot, x.points)).collect();
        let mut i = 0;
        while i < found.len() {
            let b = whole.at(found[i].0);
            if b == whole.blocks() {
                break;
            }
            crate::cancel::check(r.token)?;
            let last = whole.last(b);
            let end = i + found[i..].partition_point(|x| x.0 <= last);
            whole.meet(b, &found[i..end], &mut both)?;
            for &(at, code) in &both {
                let at = i + at as usize;
                let score = r.scores.of(r.lengths.of(found[at].0), code);
                adds[at] = weights.whole.points(score);
            }
            i = end;
        }
    }
    // The parts are looked for only in the documents without the whole word
    // that they can bring into the page: often in none, or in few enough to
    // pass over most blocks.
    let w = weights.part;
    let best = r.best(term, true)?;
    let need = top.need() - rest;
    let left: Vec<usize> = (0..found.len())
        .filter(|&n| best > 0.0 && adds[n] == 0 && found[n].points + w.points(best) >= need)
        .collect();
    let Some(high) = left.iter().map(|&n| found[n].points).max() else {
        r.lengths.check()?;
        return Ok(adds);
    };
    let candidates = left.iter().map(|&n| (found[n].slot, found[n].points));
    room.set(r.lengths.len(), candidates);
    let mut lists = r.lists(term, true, |best| w.points(best) >= need - high)?;
    let short = split_short(&mut lists);
    let (lengths, scores) = (&mut r.lengths, r.scores);
    {
        // `keep` and `each` both look at the candidates.
        let shared = std::cell::RefCell::new(&mut *room);
        let keep = |s: u32| shared.borrow().has(s);
        let mut each = |s: u32, code: u8| {
            let points = w.points(scores.of(lengths.of(s), code));
            let mut room = shared.borrow_mut();
            let at = room.at(s);
            room.now[at] = room.now[at].min(-points);
        };
        for list in lists {
            let mut postings = r.words.open_list(&list)?;
            for b in 0..postings.blocks() {
                crate::cancel::check(r.token)?;
                let (from, to) = (postings.from(b) as usize, postings.last(b) as usize);
                let most = {
                    let near = &shared.borrow().near[from / LIST..=to / LIST];
                    near.iter().copied().max().unwrap_or(0)
                };
                if most == 0 || most + w.points(postings.best(b)) < need {
                    continue;
                }
                postings.block_of(b, keep, &mut each)?;
            }
        }
        let mut reader = ShortLists::default();
        for (n, list) in short.iter().enumerate() {
            if n.is_multiple_of(64) {
                crate::cancel::check(r.token)?;
            }
            reader.read(r.words, list, keep, &mut each)?;
        }
    }
    r.lengths.check()?;
    for (&n, &points) in left.iter().zip(&room.now) {
        adds[n] = points;
    }
    Ok(adds)
}

#[cfg(test)]
#[path = "relevance_tests.rs"]
mod tests;
