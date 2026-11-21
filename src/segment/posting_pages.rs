//! Query-local bounded pages for posting membership. No persisted state.
use super::{DiskIndex, Posting};
use crate::{Error, Result};
use std::collections::BTreeMap;

const IDS: u32 = 1024;
const BYTES: usize = (IDS as usize + 2) * 4;
// Includes boundary IDs, page-map and bounded progress-hint bookkeeping.
const COST: usize = BYTES + 384;
const LIMIT: usize = 128 * 1024;
struct Page {
    posting: Posting,
    base: u32,
    begin: u32,
    used: u64,
    bytes: Box<[u8; BYTES]>,
}
#[derive(Clone, Copy)]
struct Hint {
    count: u32,
    target: u32,
    slot: u32,
    used: u64,
}
pub(super) struct Pages {
    capacity: usize,
    clock: u64,
    pages: Vec<Page>,
    slots: BTreeMap<(u64, u32), usize>,
    hints: BTreeMap<u64, Hint>,
    #[cfg(feature = "experimental-compressed-postings")]
    packed: Blocks,
}

/// SEG06 counterpart of the pages: block tables and decoded 128-id blocks,
/// least recently used out, within the same byte allowance.
#[cfg(feature = "experimental-compressed-postings")]
#[derive(Default)]
struct Blocks {
    limit: usize,
    bytes: usize,
    /// Posting offset -> (id count, table, last use).
    tables: BTreeMap<u64, CachedTable>,
    /// (posting offset, block) -> (ids, last use).
    blocks: BTreeMap<(u64, u32), (Vec<u32>, u64)>,
}
/// Id count, (first id, byte offset) per block, last use.
#[cfg(feature = "experimental-compressed-postings")]
type CachedTable = (u32, Vec<(u32, u32)>, u64);
#[cfg(feature = "experimental-compressed-postings")]
const ENTRY_COST: usize = 96;
#[cfg(feature = "experimental-compressed-postings")]
impl Blocks {
    fn evict(&mut self) {
        while self.bytes > self.limit {
            let table = self
                .tables
                .iter()
                .min_by_key(|(_, v)| v.2)
                .map(|(k, v)| (*k, v.2));
            let block = self
                .blocks
                .iter()
                .min_by_key(|(_, v)| v.1)
                .map(|(k, v)| (*k, v.1));
            match (table, block) {
                (Some((k, t)), Some((_, b))) if t <= b => {
                    let (_, entries, _) = self.tables.remove(&k).unwrap();
                    self.bytes -= entries.len() * 8 + ENTRY_COST;
                }
                (_, Some((k, _))) => {
                    let (ids, _) = self.blocks.remove(&k).unwrap();
                    self.bytes -= ids.len() * 4 + ENTRY_COST;
                }
                (Some((k, _)), None) => {
                    let (_, entries, _) = self.tables.remove(&k).unwrap();
                    self.bytes -= entries.len() * 8 + ENTRY_COST;
                }
                (None, None) => return,
            }
        }
    }
}
impl Pages {
    pub(super) fn empty() -> Self {
        Self {
            capacity: 0,
            clock: 0,
            pages: Vec::new(),
            slots: BTreeMap::new(),
            hints: BTreeMap::new(),
            #[cfg(feature = "experimental-compressed-postings")]
            packed: Blocks::default(),
        }
    }
    pub(super) fn new(groups: &[Vec<Posting>], budget: &mut usize, records: usize) -> Self {
        let needed = groups.iter().any(|g| {
            let n = g.iter().map(|p| p.count as usize).sum::<usize>();
            (n > 4096 || n.saturating_mul(4) > *budget)
                && g.iter().any(|p| p.count as usize != records)
        });
        let capacity = if needed {
            (*budget).min(LIMIT) / COST
        } else {
            0
        };
        *budget -= capacity * COST;
        Self {
            capacity,
            clock: 0,
            pages: Vec::new(),
            slots: BTreeMap::new(),
            hints: BTreeMap::new(),
            #[cfg(feature = "experimental-compressed-postings")]
            packed: Blocks {
                limit: capacity * COST,
                ..Blocks::default()
            },
        }
    }
    /// Membership in a SEG06 posting through the cached table and block.
    #[cfg(feature = "experimental-compressed-postings")]
    fn packed_contains(&mut self, index: &DiskIndex, p: Posting, id: u32) -> Result<bool> {
        use super::packed_postings::{block_for, read_block, read_table};
        let limit = u32::try_from(index.len()).unwrap_or(u32::MAX);
        let read = |at: u64, bytes: &mut [u8]| index.read_at(at, bytes);
        self.clock = self.clock.saturating_add(1);
        let clock = self.clock;
        let cache = &mut self.packed;
        match cache.tables.get_mut(&p.offset) {
            Some((count, _, used)) => {
                if *count != p.count {
                    return Err(Error::Corrupt("posting cache identity mismatch".into()));
                }
                *used = clock;
            }
            None => {
                let table = read_table(read, p.offset, p.len, p.count)?;
                cache.bytes += table.len() * 8 + ENTRY_COST;
                cache.tables.insert(p.offset, (p.count, table, clock));
            }
        }
        let table = &cache.tables[&p.offset].1;
        let Some(b) = block_for(table, p.count, id) else {
            return Ok(false);
        };
        let key = (p.offset, b as u32);
        if let Some((ids, used)) = cache.blocks.get_mut(&key) {
            *used = clock;
            #[cfg(feature = "diagnostic-timing")]
            crate::timing::count("query.posting_block_hits", 1);
            let found = ids.binary_search(&id).is_ok();
            return Ok(found);
        }
        #[cfg(feature = "diagnostic-timing")]
        let _span = crate::timing::span("query.posting_block_read");
        let mut ids = Vec::new();
        read_block(read, p.offset, p.len, p.count, table, b, limit, &mut ids)?;
        let found = ids.binary_search(&id).is_ok();
        cache.bytes += ids.len() * 4 + ENTRY_COST;
        cache.blocks.insert(key, (ids, clock));
        cache.evict();
        Ok(found)
    }
    pub(super) fn contains_group(
        &mut self,
        index: &DiskIndex,
        group: &[Posting],
        id: u32,
    ) -> Result<bool> {
        if self.capacity == 0 {
            return index.group_contains(group, id);
        }
        // Pages hold raw u32 ids; packed postings cache tables and blocks.
        #[cfg(feature = "experimental-compressed-postings")]
        if index.packed {
            for &p in group {
                if p.count as usize == index.live_records || self.packed_contains(index, p, id)? {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        for &p in group {
            if p.count as usize == index.live_records {
                return Ok(true);
            }
            if self.contains(p, id, index.len(), |at, bytes| index.read_at(at, bytes))? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn contains(
        &mut self,
        p: Posting,
        target: u32,
        records: usize,
        mut read: impl FnMut(u64, &mut [u8]) -> Result<()>,
    ) -> Result<bool> {
        if self.capacity == 0 {
            return Err(Error::Corrupt("posting cursor without allowance".into()));
        }
        let hint = self.hints.get(&p.offset).copied();
        if hint.is_some_and(|h| h.count != p.count) {
            return Err(Error::Corrupt("posting cursor identity mismatch".into()));
        }
        let slot = if let Some(h) = hint.filter(|h| h.target <= target) {
            let mut slot = h.slot;
            while slot < p.count {
                self.id_at(p, slot, records, &mut read)?;
                let base = slot / IDS * IDS;
                let page = &self.pages[self.slots[&(p.offset, base)]];
                let end = p.count.min(base.saturating_add(IDS));
                let (mut lo, mut hi) = (slot, end);
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    let at = (mid - page.begin) as usize * 4;
                    let id = u32::from_le_bytes(page.bytes[at..at + 4].try_into().unwrap());
                    if id < target {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                slot = lo;
                if slot < end {
                    break;
                }
                #[cfg(feature = "diagnostic-timing")]
                crate::timing::count("query.posting_cursor_page_advances", 1);
            }
            slot
        } else {
            // New/evicted hint, or a new seed list whose IDs moved backwards.
            // Keep a bounded binary fallback; no scan from zero on every reset.
            let (mut lo, mut hi) = (0, p.count);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if self.id_at(p, mid, records, &mut read)? < target {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            lo
        };
        let found = slot < p.count && self.id_at(p, slot, records, &mut read)? == target;
        if !self.hints.contains_key(&p.offset) && self.hints.len() == self.capacity {
            let old = *self.hints.iter().min_by_key(|(_, h)| h.used).unwrap().0;
            self.hints.remove(&old);
        }
        self.hints.insert(
            p.offset,
            Hint {
                count: p.count,
                target,
                slot,
                used: self.clock,
            },
        );
        Ok(found)
    }
    fn id_at(
        &mut self,
        p: Posting,
        slot: u32,
        records: usize,
        read: impl FnOnce(u64, &mut [u8]) -> Result<()>,
    ) -> Result<u32> {
        if slot >= p.count || self.capacity == 0 {
            return Err(Error::Corrupt("posting page slot bounds".into()));
        }
        self.clock = self.clock.saturating_add(1);
        let base = slot / IDS * IDS;
        let key = (p.offset, base);
        let n = if let Some(&n) = self.slots.get(&key) {
            #[cfg(feature = "diagnostic-timing")]
            crate::timing::count("query.posting_page_hits", 1);
            if self.pages[n].posting != p {
                return Err(Error::Corrupt("posting page identity mismatch".into()));
            }
            n
        } else {
            #[cfg(feature = "diagnostic-timing")]
            let _span = crate::timing::span("query.posting_page_read");
            let mut page = if self.pages.len() == self.capacity {
                let n = self
                    .pages
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, p)| p.used)
                    .unwrap()
                    .0;
                let old = self.pages.swap_remove(n);
                self.slots.remove(&(old.posting.offset, old.base));
                if n < self.pages.len() {
                    let moved = &self.pages[n];
                    self.slots.insert((moved.posting.offset, moved.base), n);
                }
                old
            } else {
                Page {
                    posting: p,
                    base,
                    begin: 0,
                    used: 0,
                    bytes: Box::new([0; BYTES]),
                }
            };
            // Read both adjacent IDs too: a page boundary cannot conceal a
            // duplicate/inversion. Full source/index checks still run upstream.
            let begin = base.saturating_sub(1);
            let end = p.count.min(base.saturating_add(IDS + 1));
            let bytes = (end - begin) as usize * 4;
            let at = p
                .offset
                .checked_add(u64::from(begin) * 4)
                .ok_or_else(|| Error::Corrupt("posting page offset overflow".into()))?;
            read(at, &mut page.bytes[..bytes])?;
            let mut previous = None;
            for word in page.bytes[..bytes].as_chunks::<4>().0 {
                let id = u32::from_le_bytes(*word);
                if id as usize >= records || previous.is_some_and(|old| old >= id) {
                    return Err(Error::Corrupt("invalid sorted posting page".into()));
                }
                previous = Some(id);
            }
            page.posting = p;
            page.base = base;
            page.begin = begin;
            let n = self.pages.len();
            self.pages.push(page);
            self.slots.insert(key, n);
            n
        };
        let page = &mut self.pages[n];
        page.used = self.clock;
        let at = (slot - page.begin) as usize * 4;
        Ok(u32::from_le_bytes(
            page.bytes[at..at + 4].try_into().unwrap(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Posting, Vec<u8>) {
        let p = Posting::raw(64, 10_000);
        let mut bytes = vec![0; 64];
        for id in 0..p.count {
            bytes.extend_from_slice(&(id * 3).to_le_bytes());
        }
        (p, bytes)
    }
    fn get(cache: &mut Pages, p: Posting, bytes: &[u8], slot: u32) -> Result<u32> {
        cache.id_at(p, slot, 30_000, |at, out| {
            let data = bytes
                .get(at as usize..at as usize + out.len())
                .ok_or_else(|| Error::Corrupt("cut posting".into()))?;
            out.copy_from_slice(data);
            Ok(())
        })
    }
    #[test]
    fn bounded_eviction_and_reverse_page_visits_preserve_ids() {
        let (p, bytes) = fixture();
        let mut budget = COST * 2;
        let mut cache = Pages::new(&[vec![p]], &mut budget, 30_000);
        assert_eq!(budget, 0);
        for slot in [0, 1023, 1024, 9999, 5000, 1, 6000, 2048, 2047] {
            assert_eq!(get(&mut cache, p, &bytes, slot).unwrap(), slot * 3);
            assert!(cache.pages.len() <= 2 && cache.slots.len() == cache.pages.len());
        }
    }
    #[test]
    fn advancing_membership_and_backwards_reset_match_binary_oracle() {
        let (p, bytes) = fixture();
        let mut budget = COST * 2;
        let mut cache = Pages::new(&[vec![p]], &mut budget, 30_000);
        let targets = (0..30_003).step_by(13).chain((0..30_000).rev().step_by(97));
        for target in targets {
            let found = cache
                .contains(p, target, 30_000, |at, out| {
                    out.copy_from_slice(&bytes[at as usize..at as usize + out.len()]);
                    Ok(())
                })
                .unwrap();
            assert_eq!(found, target < 30_000 && target % 3 == 0, "target {target}");
            assert!(cache.pages.len() <= 2 && cache.hints.len() <= 2);
        }
    }
    #[test]
    fn cut_order_boundary_and_out_of_range_fail_without_caching_bad_page() {
        let (p, original) = fixture();
        for (slot, value) in [(100, 0), (1024, 3069), (9999, 30_000)] {
            let mut bytes = original.clone();
            let at = 64 + slot * 4;
            bytes[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
            let mut budget = COST;
            let mut cache = Pages::new(&[vec![p]], &mut budget, 30_000);
            let visit = if slot == 1024 { 1023 } else { slot as u32 };
            assert!(get(&mut cache, p, &bytes, visit).is_err());
            assert!(cache.pages.is_empty());
        }
        let mut budget = COST;
        let mut cache = Pages::new(&[vec![p]], &mut budget, 30_000);
        assert!(get(&mut cache, p, &original[..original.len() - 1], 9999).is_err());
        assert!(get(&mut cache, p, &original, p.count).is_err());
        assert_eq!(get(&mut cache, p, &original, 9999).unwrap(), 29997);
    }
}
