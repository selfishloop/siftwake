//! Wide range filters, checked candidate by candidate.
//!
//! A field can hold a different value in every document, so a range over it
//! can cover hundreds of thousands of posting lists. When few candidates have
//! to be checked, their own fields answer the range. Reading the lists into
//! one bit per record waits until the checks have cost about a quarter of it.
use super::{DiskIndex, Term};
use crate::{CancelToken, Error, Query, Range, Result};

/// Ranges over fewer lists are ordinary posting groups.
const WIDE: usize = 1024;
/// Lists that are read in the time one document's fields take, about.
const LISTS_PER_CHECK: usize = 32;
/// Lists handled at a time while they are read.
const BATCH: usize = 4096;

/// The ranges of one query over one run that are not posting groups.
#[derive(Default)]
pub(super) struct Wide {
    ranges: Vec<(Range, Vec<(Term, Term)>)>,
    /// Lists under all ranges, at most.
    lists: usize,
    checked: usize,
    /// Records in every range, once read.
    set: Option<Vec<u64>>,
}

impl Wide {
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
        if lists < WIDE {
            return false;
        }
        self.lists += lists;
        self.ranges.push((range.clone(), bounds));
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
        if !self.is_empty() && candidates > self.lists / LISTS_PER_CHECK {
            self.read(index, cancel)?;
        }
        Ok(())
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
        if self.set.is_none() && self.checked < self.lists / (4 * LISTS_PER_CHECK) {
            self.checked += 1;
            match index.read_fields(id) {
                Ok(fields) => {
                    // The value the range lists hold: `segment::terms`.
                    return Ok(self.ranges.iter().all(|(r, _)| {
                        (fields.get(&r.field).and_then(serde_json::Value::as_i64))
                            .is_some_and(|n| r.min <= n && n <= r.max)
                    }));
                }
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
        for (_, bounds) in &self.ranges {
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
