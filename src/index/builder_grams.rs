//! Builder-only gram dictionary. A builder index only appends postings and is
//! read once, in order, when its run is written. Grams stay packed as three
//! 21-bit scalars (`packed_grams`), whose numeric order is the UTF-8 string
//! order, and become strings only when the sealed dictionary is read. They
//! live in fixed-size chunks (no reallocation copies) found through an
//! open-addressing table of u32 indexes (std `RandomState` hashing, so crafted
//! text cannot force long probe chains). Sealing drops the table and sorts a
//! u32 order once. Postings receive ids in the same order as the ordered-map
//! path, and byte accounting uses the gram's UTF-8 length, so the emitted
//! dictionary and the allowance are unchanged.
use super::{BTreeMap, Posting, packed_grams};
use std::hash::BuildHasher;

const EMPTY: u32 = u32::MAX;
const CHUNK_BITS: u32 = 12;
const CHUNK: usize = 1 << CHUNK_BITS;

#[derive(Default)]
pub(super) struct Pending {
    chunks: Vec<Vec<(u64, Posting)>>,
    len: usize,
    table: Vec<u32>,
    /// Entry indexes in key order once sealed.
    order: Option<Vec<u32>>,
    hasher: std::collections::hash_map::RandomState,
}

impl Pending {
    fn entry(&self, i: u32) -> &(u64, Posting) {
        &self.chunks[(i >> CHUNK_BITS) as usize][i as usize & (CHUNK - 1)]
    }
    fn home(&self, key: u64, len: usize) -> usize {
        self.hasher.hash_one(key) as usize & (len - 1)
    }
    fn grow(&mut self) {
        let len = (self.table.len() * 2).max(1024);
        let mut table = vec![EMPTY; len];
        for i in 0..self.len as u32 {
            let mut at = self.home(self.entry(i).0, len);
            while table[at] != EMPTY {
                at = (at + 1) & (len - 1);
            }
            table[at] = i;
        }
        self.table = table;
    }
    /// Same posting insert and byte accounting as the ordered-map path.
    pub(super) fn add(&mut self, key: u64, id: u32, bytes: &mut usize) {
        debug_assert!(self.order.is_none(), "add after seal");
        // Load factor at most 1/2; entries stay far below u32::MAX under the
        // builder index allowance.
        if (self.len + 1) * 2 > self.table.len() {
            self.grow();
        }
        let mask = self.table.len() - 1;
        let mut at = self.home(key, self.table.len());
        loop {
            let i = self.table[at];
            if i == EMPTY {
                let mut posting = Posting::default();
                posting.insert(id);
                if self.len.is_multiple_of(CHUNK) {
                    self.chunks.push(Vec::with_capacity(CHUNK));
                }
                self.chunks.last_mut().unwrap().push((key, posting));
                self.table[at] = self.len as u32;
                self.len += 1;
                *bytes += 96 + packed_grams::utf8_len(key);
                return;
            }
            if self.entry(i).0 == key {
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
        order.sort_unstable_by_key(|i| self.entry(*i).0);
        self.order = Some(order);
    }
    pub(super) fn sealed(&self) -> bool {
        self.order.is_some()
    }
    /// Grams in string order with their postings; empty before `seal`.
    pub(super) fn sorted(&self) -> impl Iterator<Item = (String, &Posting)> {
        self.order.iter().flatten().map(move |i| {
            let (key, posting) = self.entry(*i);
            (packed_grams::string(*key), posting)
        })
    }
    /// Merge into an ordered dictionary that already holds grams.
    pub(super) fn seal_into(mut self, target: &mut BTreeMap<String, Posting>) {
        self.seal();
        let order = self.order.take().unwrap_or_default();
        let mut slots: Vec<Option<(u64, Posting)>> =
            self.chunks.into_iter().flatten().map(Some).collect();
        for i in order {
            let (key, posting) = slots[i as usize].take().expect("each entry once");
            match target.entry(packed_grams::string(key)) {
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
    fn packed_builder_grams_seal_to_the_ordered_dictionary() {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        // One- to four-byte UTF-8 scalars, nulls and the highest scalar, so
        // numeric key order is checked against string order.
        let alphabet: Vec<char> =
            "\0aAzİışŞ东京🦀\u{7f}\u{80}\u{7ff}\u{800}\u{ffff}\u{10000}\u{10ffff}"
                .chars()
                .collect();
        let mut reference = BTreeMap::new();
        let mut pending = Pending::default();
        let (mut ref_bytes, mut pend_bytes) = (0usize, 0usize);
        for id in 0..3000u32 {
            let count = 1 + (next() % 200) as usize;
            let grams: std::collections::BTreeSet<String> = (0..count)
                .map(|_| {
                    let n = next();
                    if n % 5 == 0 {
                        return "ort".to_owned();
                    }
                    (0..3)
                        .map(|k| alphabet[((n >> (k * 8)) % alphabet.len() as u64) as usize])
                        .collect()
                })
                .collect();
            for gram in &grams {
                ordered(&mut reference, gram, id, &mut ref_bytes);
                pending.add(packed_grams::key(gram), id, &mut pend_bytes);
            }
        }
        assert_eq!(ref_bytes, pend_bytes);
        pending.seal();
        assert_eq!(pending.sorted().count(), reference.len());
        for ((ak, av), (bk, bv)) in reference.iter().zip(pending.sorted()) {
            assert_eq!(*ak, bk);
            assert_eq!(av.iter().collect::<Vec<_>>(), bv.iter().collect::<Vec<_>>());
            assert_eq!(av.heap_bytes(), bv.heap_bytes());
        }
        // Sealing into a dictionary that already has grams merges postings.
        let mut target: BTreeMap<String, Posting> = BTreeMap::new();
        let mut expect = BTreeMap::new();
        let (mut bytes, mut seeded) = (0, 0);
        for gram in ["aaa", "ort", "zzz"].map(str::to_owned) {
            ordered(&mut target, &gram, 1, &mut seeded);
            ordered(&mut expect, &gram, 1, &mut bytes);
        }
        let mut later = Pending::default();
        let mut later_bytes = 0;
        for gram in ["bbb", "ort", "zzz"].map(str::to_owned) {
            later.add(packed_grams::key(&gram), 5, &mut later_bytes);
            ordered(&mut expect, &gram, 5, &mut bytes);
        }
        later.seal_into(&mut target);
        same(&expect, &target);
        let mut empty = BTreeMap::new();
        Pending::default().seal_into(&mut empty);
        assert!(empty.is_empty());
    }
}
