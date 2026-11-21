//! Experimental SEG06 posting encoding (stage 1: codec only, not yet used by
//! any index writer or reader).
//!
//! A posting is a strictly increasing list of run slot ids. SEG05 stores it as
//! raw little-endian u32 values. SEG06 stores it as gaps:
//!
//! * **Short list (`count <= BLOCK`):** varint of the first id, then a varint
//!   gap (`id - previous`, always > 0) per following id.
//! * **Long list (`count > BLOCK`):** a block table, then the blocks. There
//!   are `count.div_ceil(BLOCK)` blocks. The table has one 8-byte entry per
//!   block: the block's first id (u32 LE) and the byte offset of its gaps
//!   after the table (u32 LE). A block holds the varint gaps of its ids after
//!   the first; the first id is in the table.
//!
//! The table lets a reader find "the n-th id" or "is id x present" by reading
//! one table entry range and decoding one block, so positional access stays
//! bounded. Every decode validates: varint length, strictly increasing ids,
//! ids below the run's slot count, monotone table entries and exact byte
//! length. Malformed bytes are `Error::Corrupt`, never a panic.
use crate::{Error, Result};

/// Ids per block of a long list.
pub(crate) const BLOCK: usize = 128;
const ENTRY: usize = 8;

fn corrupt(what: &str) -> Error {
    Error::Corrupt(format!("packed posting {what}"))
}

fn put_varint(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// Varint at `*at`; at most five bytes, value must fit in u32.
fn varint(bytes: &[u8], at: &mut usize) -> Result<u32> {
    let mut value = 0u64;
    for shift in (0..35).step_by(7) {
        let b = *bytes.get(*at).ok_or_else(|| corrupt("varint bounds"))?;
        *at += 1;
        value |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return u32::try_from(value).map_err(|_| corrupt("varint range"));
        }
    }
    Err(corrupt("varint length"))
}

/// Encoded bytes of a strictly increasing, non-empty id list.
pub(crate) fn encode(ids: &[u32], out: &mut Vec<u8>) -> Result<()> {
    if ids.is_empty() || ids.windows(2).any(|w| w[0] >= w[1]) {
        return Err(Error::Invalid("packed posting needs increasing ids".into()));
    }
    if ids.len() <= BLOCK {
        put_varint(out, ids[0]);
        for w in ids.windows(2) {
            put_varint(out, w[1] - w[0]);
        }
        return Ok(());
    }
    let blocks = ids.len().div_ceil(BLOCK);
    let table_at = out.len();
    out.resize(table_at + blocks * ENTRY, 0);
    let data_at = out.len();
    for (b, block) in ids.chunks(BLOCK).enumerate() {
        let offset = u32::try_from(out.len() - data_at)
            .map_err(|_| Error::Invalid("packed posting too large".into()))?;
        let entry = table_at + b * ENTRY;
        out[entry..entry + 4].copy_from_slice(&block[0].to_le_bytes());
        out[entry + 4..entry + 8].copy_from_slice(&offset.to_le_bytes());
        for w in block.windows(2) {
            put_varint(out, w[1] - w[0]);
        }
    }
    Ok(())
}

/// Number of table bytes of a list with `count` ids.
pub(crate) fn table_len(count: u32) -> usize {
    if count as usize <= BLOCK {
        0
    } else {
        (count as usize).div_ceil(BLOCK) * ENTRY
    }
}

/// Ids in block `b` of a list with `count` ids.
pub(crate) fn block_ids(count: u32, b: usize) -> usize {
    (count as usize - b * BLOCK).min(BLOCK)
}

/// One posting's encoded bytes, with its id count and the run slot count.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    bytes: &'a [u8],
    count: u32,
    limit: u32,
}

impl<'a> View<'a> {
    pub(crate) fn new(bytes: &'a [u8], count: u32, limit: u32) -> Result<Self> {
        if count == 0 || count > limit || bytes.len() < table_len(count) {
            return Err(corrupt("header"));
        }
        Ok(Self {
            bytes,
            count,
            limit,
        })
    }
    pub(crate) fn blocks(&self) -> usize {
        if self.count as usize <= BLOCK {
            1
        } else {
            (self.count as usize).div_ceil(BLOCK)
        }
    }
    /// Table entry of block `b` of a long list: (first id, data offset).
    fn entry(&self, b: usize) -> (u32, usize) {
        let at = b * ENTRY;
        let e = &self.bytes[at..at + ENTRY];
        (
            u32::from_le_bytes(e[..4].try_into().unwrap()),
            u32::from_le_bytes(e[4..].try_into().unwrap()) as usize,
        )
    }
    /// Byte range of block `b`'s gaps and its first id, table checked
    /// against its neighbours.
    fn block_range(&self, b: usize) -> Result<(u32, usize, usize)> {
        let table = table_len(self.count);
        let (first, start) = self.entry(b);
        let end = if b + 1 < self.blocks() {
            let (next, end) = self.entry(b + 1);
            if next <= first {
                return Err(corrupt("table order"));
            }
            end
        } else {
            self.bytes.len() - table
        };
        if start > end || table + end > self.bytes.len() || first >= self.limit {
            return Err(corrupt("table bounds"));
        }
        if b == 0 && start != 0 {
            return Err(corrupt("table start"));
        }
        Ok((first, table + start, table + end))
    }
    /// Visit block `b` (the whole list when short) in order until `visit`
    /// returns false. A block read to its end is fully validated: gaps,
    /// exact length, order against the next block and the slot limit.
    fn walk(&self, b: usize, mut visit: impl FnMut(u32) -> bool) -> Result<()> {
        if b >= self.blocks() {
            return Err(corrupt("block index"));
        }
        let (mut id, bytes, ids, next) = if self.count as usize <= BLOCK {
            let mut at = 0;
            let first = varint(self.bytes, &mut at)?;
            (first, &self.bytes[at..], self.count as usize, None)
        } else {
            let (first, start, end) = self.block_range(b)?;
            let next = (b + 1 < self.blocks()).then(|| self.entry(b + 1).0);
            (
                first,
                &self.bytes[start..end],
                block_ids(self.count, b),
                next,
            )
        };
        if id >= self.limit {
            return Err(corrupt("slot bounds"));
        }
        if !visit(id) {
            return Ok(());
        }
        let mut at = 0;
        for _ in 1..ids {
            let gap = match bytes.get(at) {
                Some(&g) if g < 0x80 => {
                    at += 1;
                    u32::from(g)
                }
                _ => varint(bytes, &mut at)?,
            };
            id = id
                .checked_add(gap)
                .filter(|&id| gap > 0 && id < self.limit)
                .ok_or_else(|| corrupt("gap"))?;
            if !visit(id) {
                return Ok(());
            }
        }
        if at != bytes.len() {
            return Err(corrupt("block length"));
        }
        if next.is_some_and(|next| id >= next) {
            return Err(corrupt("block order"));
        }
        Ok(())
    }
    /// Decode block `b` into `out`, replacing its contents.
    pub(crate) fn block(&self, b: usize, out: &mut Vec<u32>) -> Result<()> {
        out.clear();
        self.walk(b, |id| {
            out.push(id);
            true
        })
    }
    /// Every id, validating the whole list.
    pub(crate) fn decode(&self, out: &mut Vec<u32>) -> Result<()> {
        out.clear();
        out.reserve(self.count as usize);
        for b in 0..self.blocks() {
            self.walk(b, |id| {
                out.push(id);
                true
            })?;
        }
        if out.len() != self.count as usize {
            return Err(corrupt("count"));
        }
        Ok(())
    }
    /// The id at position `n`; decodes only up to it within one block.
    pub(crate) fn get(&self, n: u32) -> Result<u32> {
        if n >= self.count {
            return Err(corrupt("position"));
        }
        let (b, mut left) = if self.count as usize <= BLOCK {
            (0, n as usize)
        } else {
            (n as usize / BLOCK, n as usize % BLOCK)
        };
        let mut found = None;
        self.walk(b, |id| {
            if left == 0 {
                found = Some(id);
                return false;
            }
            left -= 1;
            true
        })?;
        found.ok_or_else(|| corrupt("position"))
    }
    /// Whether `id` is in the list; reads at most one block, up to `id`.
    pub(crate) fn contains(&self, id: u32) -> Result<bool> {
        let b = if self.count as usize <= BLOCK {
            0
        } else {
            // Last block whose first id is <= id.
            let (mut lo, mut hi) = (0, self.blocks());
            while lo < hi {
                let mid = (lo + hi) / 2;
                if self.entry(mid).0 <= id {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            if lo == 0 {
                return Ok(false);
            }
            lo - 1
        };
        let mut found = false;
        self.walk(b, |x| {
            found = x == id;
            x < id
        })?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(ids: &[u32], limit: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        encode(ids, &mut bytes).unwrap();
        let view = View::new(&bytes, ids.len() as u32, limit).unwrap();
        let mut out = Vec::new();
        view.decode(&mut out).unwrap();
        assert_eq!(out, ids);
        for (n, &id) in ids.iter().enumerate() {
            assert_eq!(view.get(n as u32).unwrap(), id);
        }
        for &id in ids {
            assert!(view.contains(id).unwrap());
        }
        for probe in [0, 1, ids[0].wrapping_sub(1), ids[ids.len() - 1] + 1] {
            assert_eq!(view.contains(probe).unwrap(), ids.contains(&probe));
        }
        for w in ids.windows(2) {
            if w[1] - w[0] > 1 {
                assert!(!view.contains(w[0] + 1).unwrap());
            }
        }
        bytes
    }

    #[test]
    fn short_long_and_boundary_lists_round_trip() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for len in [1, 2, 127, 128, 129, 255, 256, 257, 1023, 1024, 1025, 5000] {
            for spread in [1u64, 2, 37, 70_000, 1 << 24] {
                let mut ids = Vec::with_capacity(len);
                let mut id = next() % 1000;
                for _ in 0..len {
                    if id >= u64::from(u32::MAX - 2) {
                        break;
                    }
                    ids.push(id as u32);
                    id += 1 + next() % spread;
                }
                roundtrip(&ids, u32::MAX);
            }
        }
        // Dense list: one byte per gap after the table.
        let dense: Vec<u32> = (0..1000).collect();
        let bytes = roundtrip(&dense, 1000);
        assert_eq!(bytes.len(), table_len(1000) + 1000 - 8);
        // Highest ids and largest gaps.
        roundtrip(&[0, u32::MAX - 1], u32::MAX);
        roundtrip(&[u32::MAX - 2], u32::MAX);
        let wide: Vec<u32> = (0..300).map(|n| n * 14_000_000).collect();
        roundtrip(&wide, u32::MAX);
    }

    #[test]
    fn encoder_rejects_empty_or_unordered_lists() {
        let mut out = Vec::new();
        assert!(encode(&[], &mut out).is_err());
        assert!(encode(&[3, 3], &mut out).is_err());
        assert!(encode(&[4, 2], &mut out).is_err());
    }

    #[test]
    fn malformed_bytes_are_corrupt_never_a_panic() {
        let short: Vec<u32> = vec![2, 9, 300, 70_000];
        let long: Vec<u32> = (0..400).map(|n| n * 3 + 1).collect();
        for ids in [&short, &long] {
            let mut good = Vec::new();
            encode(ids, &mut good).unwrap();
            let count = ids.len() as u32;
            let limit = ids[ids.len() - 1] + 1;
            let check = |bytes: &[u8], count: u32, limit: u32| -> bool {
                let Ok(view) = View::new(bytes, count, limit) else {
                    return true;
                };
                let mut out = Vec::new();
                let whole = view.decode(&mut out);
                let decoded_same = whole.as_ref().is_ok() && out == **ids;
                // Positional and membership reads never panic either.
                for n in 0..count {
                    let _ = view.get(n);
                }
                let _ = view.contains(ids[0]);
                whole.is_err() || decoded_same
            };
            // Truncation, extension, and every single-byte change.
            for cut in 0..good.len() {
                assert!(check(&good[..cut], count, limit), "cut {cut}");
            }
            let mut longer = good.clone();
            longer.push(0);
            assert!(check(&longer, count, limit));
            let mut extra = Vec::new();
            for at in 0..good.len() {
                for flip in [0x01u8, 0x80, 0xff] {
                    let mut bad = good.clone();
                    bad[at] ^= flip;
                    // A change may still decode to some valid list; it must
                    // then be detected by the caller's checksum, but the
                    // codec itself must not panic or accept out-of-order ids.
                    if let Ok(view) = View::new(&bad, count, limit) {
                        if view.decode(&mut extra).is_ok() {
                            assert!(extra.windows(2).all(|w| w[0] < w[1]));
                            assert!(extra.iter().all(|&id| id < limit));
                            assert_eq!(extra.len(), count as usize);
                        }
                        for n in 0..count {
                            let _ = view.get(n);
                        }
                        let _ = view.contains(ids[1]);
                    }
                }
            }
            // Wrong count or slot limit.
            assert!(View::new(&good, 0, limit).is_err());
            assert!(check(&good, count + 1, limit));
            assert!(check(&good, count.saturating_sub(1).max(1), limit));
            let mut out = Vec::new();
            assert!(
                View::new(&good, count, limit - 1)
                    .and_then(|v| v.decode(&mut out))
                    .is_err()
            );
        }
        // Six-byte and over-range varints.
        for bytes in [
            &[0x80, 0x80, 0x80, 0x80, 0x80, 0x01][..],
            &[0xff, 0xff, 0xff, 0xff, 0x7f],
        ] {
            let mut out = Vec::new();
            assert!(
                View::new(bytes, 1, u32::MAX)
                    .unwrap()
                    .decode(&mut out)
                    .is_err()
            );
        }
        // A zero gap is a repeated id.
        let mut out = Vec::new();
        assert!(
            View::new(&[5, 0], 2, 100)
                .unwrap()
                .decode(&mut out)
                .is_err()
        );
    }

    #[test]
    fn size_matches_the_probe_model() {
        // <= BLOCK: varints only; > BLOCK: 8 bytes per block plus gaps.
        let ids: Vec<u32> = (0..129).map(|n| n * 200).collect();
        let mut bytes = Vec::new();
        encode(&ids, &mut bytes).unwrap();
        // Two blocks: table 16 bytes; 127 two-byte gaps in block 0, none in
        // block 1 (its only id is in the table).
        assert_eq!(bytes.len(), 16 + 127 * 2);
    }
}
