//! Wide range filters, checked candidate by candidate.
//!
//! A field can hold a different value in every document, so a range over it
//! can cover hundreds of thousands of posting lists. The order cache of the
//! field, if there is one, holds the value of every record. Without it, few
//! candidates are checked by their own fields; reading the lists into one bit
//! per record waits until the checks have cost about a quarter of it, or the
//! cache as much.
use super::{DiskIndex, Term};
use crate::{CancelToken, Error, Query, Range, Result};

/// Ranges over fewer lists are ordinary posting groups, which can give the
/// candidates themselves.
const WIDE: usize = 1024;
/// The same when a word gives the candidates. A group's lists are read one by
/// one before the first of them, also when the word has none in this run.
const WIDE_FOR_WORD: usize = 32;
/// Lists that are read in the time one document's fields take, about.
const LISTS_PER_CHECK: usize = 32;
/// Documents checked before an order cache nobody used yet is: its first use
/// reads all of it.
const CHECKS_BEFORE_CACHE: usize = 32;
/// Values of an order cache that are compared in the time one list is read,
/// and lists that are read in the time of one read of the cache's file, about.
const VALUES_PER_LIST: usize = 16;
const LISTS_PER_LOAD: usize = 4;
/// Lists handled at a time while they are read.
const BATCH: usize = 4096;

type Values = super::order::Reader<std::sync::Arc<super::order::OrderIndex>>;

struct One {
    range: Range,
    bounds: Vec<(Term, Term)>,
    /// The field's order cache.
    values: Option<Values>,
}

/// The ranges of one query over one run that are not posting groups.
pub(super) struct Wide {
    /// Fewest lists of a range that is taken.
    least: usize,
    ranges: Vec<One>,
    /// Lists under all ranges, at most.
    lists: usize,
    checked: usize,
    /// Values taken from order caches.
    compared: usize,
    /// Whether order caches were looked for, and those not used yet too.
    looked: Option<bool>,
    reader: super::FieldReader,
    /// Records in every range, once read.
    set: Option<Vec<u64>>,
}

impl Wide {
    /// `word`: the candidates are those of a word.
    pub(super) fn new(word: bool) -> Self {
        Self {
            least: if word { WIDE_FOR_WORD } else { WIDE },
            ranges: Vec::new(),
            lists: 0,
            checked: 0,
            compared: 0,
            looked: None,
            reader: super::FieldReader::default(),
            set: None,
        }
    }
    /// Takes `range` over `collections` if it is wide; false leaves it to the
    /// caller.
    pub(super) fn take(
        &mut self,
        index: &DiskIndex,
        scope: &str,
        collections: &std::collections::BTreeSet<&str>,
        range: &Range,
    ) -> bool {
        let Some(pages) = &index.term_pages else {
            return false;
        };
        let bounds: Vec<_> = collections
            .iter()
            .map(|c| bounds(scope, c, range))
            .collect();
        let lists = (bounds.iter())
            .map(|(min, max)| pages.range_at_most(min, max))
            .sum::<usize>();
        if lists < self.least {
            return false;
        }
        self.lists += lists;
        self.ranges.push(One {
            range: range.clone(),
            bounds,
            values: None,
        });
        true
    }
    pub(super) fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }
    /// `candidates` records will all be checked: reads the lists first when
    /// that is the cheaper way.
    pub(super) fn expect(
        &mut self,
        index: &DiskIndex,
        candidates: usize,
        cancel: Option<&CancelToken>,
    ) -> Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        self.find_values(index, candidates > CHECKS_BEFORE_CACHE)?;
        let cached = self.ranges.iter().all(|r| r.values.is_some());
        let most = if cached {
            self.lists.saturating_mul(VALUES_PER_LIST)
        } else {
            self.lists / LISTS_PER_CHECK
        };
        if candidates > most {
            self.read(index, cancel)?;
        }
        Ok(())
    }
    fn find_values(&mut self, index: &DiskIndex, now: bool) -> Result<()> {
        for r in self.ranges.iter_mut().filter(|r| r.values.is_none()) {
            r.values = index.field_values(&r.range.field, now)?;
        }
        Ok(())
    }
    /// What the order caches say about record `id`; None when they can not
    /// tell.
    fn cached(&mut self, index: &DiskIndex, id: u32) -> Result<Option<bool>> {
        let mut all = Some(true);
        for One { range, values, .. } in &mut self.ranges {
            let Some(reader) = values else {
                all = None;
                continue;
            };
            self.compared += 1;
            match reader.value(id) {
                // No value, or this very one.
                Ok(i64::MIN) if range.min == i64::MIN => all = None,
                Ok(n) if n < range.min || range.max < n => return Ok(Some(false)),
                Ok(_) => {}
                Err(Error::Corrupt(_)) => {
                    *values = None;
                    index.damaged_values(&range.field);
                    all = None;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(all)
    }
    /// Whether the values of record `id` are in every range. Called for every
    /// record of a large count, nearly always without a range.
    #[inline(always)]
    pub(super) fn contains(
        &mut self,
        index: &DiskIndex,
        id: u32,
        cancel: Option<&CancelToken>,
    ) -> Result<bool> {
        if self.ranges.is_empty() {
            return Ok(true);
        }
        self.check(index, id, cancel)
    }
    #[inline(never)]
    fn check(&mut self, index: &DiskIndex, id: u32, cancel: Option<&CancelToken>) -> Result<bool> {
        if self.set.is_none() {
            let now = self.checked >= CHECKS_BEFORE_CACHE;
            if self.looked != Some(now) {
                self.looked = Some(now);
                self.find_values(index, now)?;
            }
            let loads = self.ranges.iter().filter_map(|r| r.values.as_ref());
            let loads: usize = loads.map(|v| v.loads()).sum();
            // Few lists, or values all over the file: the lists cost less.
            if self.compared / VALUES_PER_LIST + loads * LISTS_PER_LOAD > self.lists {
                self.read(index, cancel)?;
            } else if let Some(within) = self.cached(index, id)? {
                return Ok(within);
            }
        }
        if self.set.is_none() && self.checked < self.lists / (4 * LISTS_PER_CHECK) {
            self.checked += 1;
            let ranges = self.ranges.iter().map(|r| &r.range);
            match index.fields_within(id, ranges, &mut self.reader) {
                Ok(within) => return Ok(within),
                // The lists still answer for a damaged document.
                Err(Error::Damaged(_) | Error::Corrupt(_)) => {}
                Err(e) => return Err(e),
            }
        }
        if self.set.is_none() {
            self.read(index, cancel)?;
        }
        let set = self.set.as_ref().unwrap();
        Ok(set[id as usize / 64] & (1 << (id % 64)) != 0)
    }
    fn read(&mut self, index: &DiskIndex, cancel: Option<&CancelToken>) -> Result<()> {
        let mut all: Option<Vec<u64>> = None;
        for One { bounds, .. } in &self.ranges {
            let mut set = vec![0u64; index.len().div_ceil(64)];
            for (min, max) in bounds {
                index.range_batches(min, max, BATCH, |lists| {
                    index.add_to_set(lists, cancel, &mut set)
                })?;
            }
            match &mut all {
                None => all = Some(set),
                Some(all) => all.iter_mut().zip(set).for_each(|(a, b)| *a &= b),
            }
        }
        self.set = all;
        Ok(())
    }
}

fn bounds(scope: &str, collection: &str, r: &Range) -> (Term, Term) {
    let at = |n| Term::Numeric(scope.into(), collection.into(), r.field.clone(), n);
    (at(r.min), at(r.max))
}

/// The posting groups of the query's ranges; wide ones go to `wide`.
pub(super) fn groups(
    index: &DiskIndex,
    q: &Query,
    mut wide: Option<&mut Wide>,
    groups: &mut Vec<Vec<super::Posting>>,
) -> Result<()> {
    if q.ranges.is_empty() {
        return Ok(());
    }
    let collections = index.collections(q);
    for r in &q.ranges {
        if let Some(wide) = &mut wide
            && wide.take(index, &q.scope, &collections, r)
        {
            continue;
        }
        let mut group = Vec::new();
        for c in &collections {
            let (min, max) = bounds(&q.scope, c, r);
            group.extend(index.posting_range(min, max)?);
        }
        groups.push(group);
    }
    Ok(())
}
