//! Builder-only gram dictionary. A builder index only appends postings and is
//! read once, in order, when its run is written. Grams live in fixed-size
//! chunks (no reallocation copies) found through an open-addressing table of
//! u32 indexes (std `RandomState` hashing, so crafted text cannot force long
//! probe chains). Sealing drops the table and sorts a u32 order once; the
//! entries are then read in key order without building an ordered map.
//! Postings receive ids in the same order as the ordered-map path, so the
//! emitted dictionary is identical.
use super::{BTreeMap, Posting};
use std::hash::BuildHasher;

const EMPTY: u32 = u32::MAX;
const CHUNK_BITS: u32 = 12;
const CHUNK: usize = 1 << CHUNK_BITS;

#[derive(Default)]
pub(super) struct Pending {
    chunks: Vec<Vec<(String, Posting)>>,
    len: usize,
    table: Vec<u32>,
    /// Entry indexes in key order once sealed.
    order: Option<Vec<u32>>,
    hasher: std::collections::hash_map::RandomState,
}

impl Pending {
    fn entry(&self, i: u32) -> &(String, Posting) {
        &self.chunks[(i >> CHUNK_BITS) as usize][i as usize & (CHUNK - 1)]
    }
    fn home(&self, gram: &str, len: usize) -> usize {
        self.hasher.hash_one(gram) as usize & (len - 1)
    }
    fn grow(&mut self) {
        let len = (self.table.len() * 2).max(1024);
        let mut table = vec![EMPTY; len];
        for i in 0..self.len as u32 {
            let mut at = self.home(&self.entry(i).0, len);
            while table[at] != EMPTY {
                at = (at + 1) & (len - 1);
            }
            table[at] = i;
        }
        self.table = table;
    }
    /// Same posting insert and byte accounting as the ordered-map path.
    pub(super) fn add(&mut self, gram: &String, id: u32, bytes: &mut usize) {
        debug_assert!(self.order.is_none(), "add after seal");
        // Load factor at most 1/2; entries stay far below u32::MAX under the
        // builder index allowance.
        if (self.len + 1) * 2 > self.table.len() {
            self.grow();
        }
        let mask = self.table.len() - 1;
        let mut at = self.home(gram, self.table.len());
        loop {
            let i = self.table[at];
            if i == EMPTY {
                let mut posting = Posting::default();
                posting.insert(id);
                if self.len.is_multiple_of(CHUNK) {
                    self.chunks.push(Vec::with_capacity(CHUNK));
                }
                self.chunks
                    .last_mut()
                    .unwrap()
                    .push((gram.clone(), posting));
                self.table[at] = self.len as u32;
                self.len += 1;
                *bytes += 96 + gram.len();
                return;
            }
            if self.entry(i).0 == *gram {
                let posting =
                    &mut self.chunks[(i >> CHUNK_BITS) as usize][i as usize & (CHUNK - 1)].1;
                super::gram_insert::insert(posting, id, false, bytes);
                return;
            }
            at = (at + 1) & mask;
        }
    }
    pub(super) fn seal(&mut self) {
        if self.order.is_some() {
            return;
        }
        self.table = Vec::new();
        let mut order: Vec<u32> = (0..self.len as u32).collect();
        order.sort_unstable_by(|a, b| self.entry(*a).0.cmp(&self.entry(*b).0));
        self.order = Some(order);
    }
    pub(super) fn sealed(&self) -> bool {
        self.order.is_some()
    }
    /// Entries in key order; empty before `seal`.
    pub(super) fn sorted(&self) -> impl Iterator<Item = &(String, Posting)> {
        self.order.iter().flatten().map(move |i| self.entry(*i))
    }
    /// Merge into an ordered dictionary that already holds grams.
    pub(super) fn seal_into(mut self, target: &mut BTreeMap<String, Posting>) {
        self.seal();
        let order = self.order.take().unwrap_or_default();
        let mut slots: Vec<Option<(String, Posting)>> =
            self.chunks.into_iter().flatten().map(Some).collect();
        for i in order {
            let (gram, posting) = slots[i as usize].take().expect("each entry once");
            match target.entry(gram) {
                std::collections::btree_map::Entry::Vacant(v) => {
                    v.insert(posting);
                }
                std::collections::btree_map::Entry::Occupied(mut o) => {
                    for id in posting.iter() {
                        o.get_mut().insert(id);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordered(map: &mut BTreeMap<String, Posting>, gram: &String, id: u32, bytes: &mut usize) {
        if let Some(posting) = map.get_mut(gram) {
            super::super::gram_insert::insert(posting, id, false, bytes);
        } else {
            let mut posting = Posting::default();
            posting.insert(id);
            map.insert(gram.clone(), posting);
            *bytes += 96 + gram.len();
        }
    }
    fn same(a: &BTreeMap<String, Posting>, b: &BTreeMap<String, Posting>) {
        assert_eq!(a.len(), b.len());
        for ((ak, av), (bk, bv)) in a.iter().zip(b) {
            assert_eq!(ak, bk);
            assert_eq!(av.iter().collect::<Vec<_>>(), bv.iter().collect::<Vec<_>>());
            assert_eq!(av.heap_bytes(), bv.heap_bytes());
        }
    }

    #[test]
    fn hashed_builder_grams_seal_to_the_ordered_dictionary() {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut reference = BTreeMap::new();
        let mut pending = Pending::default();
        let (mut ref_bytes, mut pend_bytes) = (0usize, 0usize);
        // Ids ascend like builder slots; posting representations change
        // between tiny, sparse and dense along the way.
        for id in 0..3000u32 {
            let count = 1 + (next() % 200) as usize;
            let grams: std::collections::BTreeSet<String> = (0..count)
                .map(|_| {
                    let n = next();
                    match n % 7 {
                        0 => "ortak".to_owned(),
                        1 => format!("{}", n % 37),
                        2 => "东京🦀".to_owned(),
                        _ => format!("g{:05}", n % 40_000),
                    }
                })
                .collect();
            for gram in &grams {
                ordered(&mut reference, gram, id, &mut ref_bytes);
                pending.add(gram, id, &mut pend_bytes);
            }
        }
        assert_eq!(ref_bytes, pend_bytes);
        pending.seal();
        assert_eq!(pending.sorted().count(), reference.len());
        for ((ak, av), (bk, bv)) in reference.iter().zip(pending.sorted()) {
            assert_eq!(ak, bk);
            assert_eq!(av.iter().collect::<Vec<_>>(), bv.iter().collect::<Vec<_>>());
            assert_eq!(av.heap_bytes(), bv.heap_bytes());
        }
        // Sealing into a dictionary that already has grams merges postings.
        let mut target: BTreeMap<String, Posting> = BTreeMap::new();
        let mut expect = BTreeMap::new();
        let mut bytes = 0;
        let mut seeded = 0;
        for gram in ["a", "ortak", "z"].map(str::to_owned) {
            ordered(&mut target, &gram, 1, &mut seeded);
            ordered(&mut expect, &gram, 1, &mut bytes);
        }
        let mut later = Pending::default();
        let mut later_bytes = 0;
        for gram in ["b", "ortak", "z"].map(str::to_owned) {
            later.add(&gram, 5, &mut later_bytes);
            ordered(&mut expect, &gram, 5, &mut bytes);
        }
        later.seal_into(&mut target);
        same(&expect, &target);
        // An empty builder seals to nothing.
        let mut empty = BTreeMap::new();
        Pending::default().seal_into(&mut empty);
        assert!(empty.is_empty());
    }
}
