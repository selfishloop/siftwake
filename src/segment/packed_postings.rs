//! Experimental SEG06 posting encoding.
//!
//! A posting is a strictly increasing list of run slot ids. SEG05 stores it as
//! raw little-endian u32 values. SEG06 splits it into blocks of `BLOCK` ids:
//!
//! * **Block:** the varint of its first id, then one varint gap
//!   (`id - previous`, always > 0) per following id.
//! * **Long list (`count > BLOCK`):** after the last block, a table with one
//!   8-byte entry per block: the block's first id (u32 LE) and the byte offset
//!   of the block from the start of the posting (u32 LE).
//! * **Short list (`count <= BLOCK`):** one block and no table.
//!
//! Blocks come first so a writer can stream ids without knowing the count; it
//! only keeps the table (8 bytes per `BLOCK` ids). The table lets a reader find
//! "the n-th id" or "is id x present" from the table and one block, so
//! positional access stays bounded. Every decode validates: varint length,
//! strictly increasing ids, ids below the run's slot count, table order and
//! bounds, each block's first id against the table, and exact byte length.
//! Malformed bytes are `Error::Corrupt`, never a panic.
use crate::{Error, Result};

/// Ids per block.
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
    if let Some(&b) = bytes.get(*at)
        && b < 0x80
    {
        *at += 1;
        return Ok(u32::from(b));
    }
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

/// Streaming writer of one posting. Keeps only the block table.
#[derive(Default)]
pub(crate) struct Encoder {
    count: u32,
    last: Option<u32>,
    written: u64,
    table: Vec<u8>,
    scratch: Vec<u8>,
}

impl Encoder {
    pub(crate) fn push(&mut self, id: u32, out: &mut impl std::io::Write) -> Result<()> {
        if self.last.is_some_and(|last| last >= id) {
            return Err(Error::Invalid("packed posting needs increasing ids".into()));
        }
        self.scratch.clear();
        if (self.count as usize).is_multiple_of(BLOCK) {
            let offset = u32::try_from(self.written)
                .map_err(|_| Error::Invalid("packed posting too large".into()))?;
            self.table.extend_from_slice(&id.to_le_bytes());
            self.table.extend_from_slice(&offset.to_le_bytes());
            put_varint(&mut self.scratch, id);
        } else {
            put_varint(&mut self.scratch, id - self.last.unwrap());
        }
        out.write_all(&self.scratch)?;
        self.written += self.scratch.len() as u64;
        self.count = self
            .count
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("packed posting count".into()))?;
        self.last = Some(id);
        Ok(())
    }
    /// Write the table (long lists only); returns (count, encoded bytes).
    pub(crate) fn finish(self, out: &mut impl std::io::Write) -> Result<(u32, u32)> {
        if self.count == 0 {
            return Ok((0, 0));
        }
        let mut len = self.written;
        if self.count as usize > BLOCK {
            out.write_all(&self.table)?;
            len += self.table.len() as u64;
        }
        let len =
            u32::try_from(len).map_err(|_| Error::Invalid("packed posting too large".into()))?;
        Ok((self.count, len))
    }
}

/// Encoded bytes of a strictly increasing, non-empty id list.
pub(crate) fn encode(ids: &[u32], out: &mut Vec<u8>) -> Result<()> {
    if ids.is_empty() {
        return Err(Error::Invalid("packed posting needs increasing ids".into()));
    }
    let mut encoder = Encoder::default();
    for &id in ids {
        encoder.push(id, out)?;
    }
    encoder.finish(out)?;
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
        if count == 0 || count > limit || bytes.len() < table_len(count) + blocks(count) {
            return Err(corrupt("header"));
        }
        Ok(Self {
            bytes,
            count,
            limit,
        })
    }
    pub(crate) fn blocks(&self) -> usize {
        blocks(self.count)
    }
    fn data_len(&self) -> usize {
        self.bytes.len() - table_len(self.count)
    }
    /// Table entry of block `b` of a long list: (first id, data offset).
    fn entry(&self, b: usize) -> (u32, usize) {
        let at = self.data_len() + b * ENTRY;
        let e = &self.bytes[at..at + ENTRY];
        (
            u32::from_le_bytes(e[..4].try_into().unwrap()),
            u32::from_le_bytes(e[4..].try_into().unwrap()) as usize,
        )
    }
    /// Byte range of block `b` and the first id the table names for it.
    fn block_range(&self, b: usize) -> Result<(Option<u32>, usize, usize)> {
        if self.count as usize <= BLOCK {
            return Ok((None, 0, self.bytes.len()));
        }
        let (first, start) = self.entry(b);
        let end = if b + 1 < self.blocks() {
            let (next, end) = self.entry(b + 1);
            if next <= first {
                return Err(corrupt("table order"));
            }
            end
        } else {
            self.data_len()
        };
        if (b == 0 && start != 0) || start >= end || end > self.data_len() {
            return Err(corrupt("table bounds"));
        }
        Ok((Some(first), start, end))
    }
    /// Visit block `b` in order until `visit` returns false. A block read to
    /// its end is fully validated: first id against the table, gaps, exact
    /// length, order against the next block and the slot limit.
    fn walk(&self, b: usize, mut visit: impl FnMut(u32) -> bool) -> Result<()> {
        if b >= self.blocks() {
            return Err(corrupt("block index"));
        }
        let (named, start, end) = self.block_range(b)?;
        let bytes = &self.bytes[start..end];
        let mut at = 0;
        let mut id = varint(bytes, &mut at)?;
        if named.is_some_and(|named| named != id) || id >= self.limit {
            return Err(corrupt("block first id"));
        }
        if !visit(id) {
            return Ok(());
        }
        for _ in 1..block_ids(self.count, b) {
            let gap = varint(bytes, &mut at)?;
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
        if b + 1 < self.blocks() && id >= self.entry(b + 1).0 {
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
        Ok(())
    }
    /// The id at position `n`; decodes only up to it within one block.
    pub(crate) fn get(&self, n: u32) -> Result<u32> {
        if n >= self.count {
            return Err(corrupt("position"));
        }
        let (b, mut left) = (n as usize / BLOCK, n as usize % BLOCK);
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

fn blocks(count: u32) -> usize {
    (count as usize).div_ceil(BLOCK).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(ids: &[u32], limit: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        encode(ids, &mut bytes).unwrap();
        // The streaming writer reports the same count and length.
        let mut streamed = Vec::new();
        let mut encoder = Encoder::default();
        for &id in ids {
            encoder.push(id, &mut streamed).unwrap();
        }
        assert_eq!(
            encoder.finish(&mut streamed).unwrap(),
            (ids.len() as u32, bytes.len() as u32)
        );
        assert_eq!(streamed, bytes);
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
        // Dense list: one byte per id plus the table.
        let dense: Vec<u32> = (0..1000).collect();
        let bytes = roundtrip(&dense, 1000);
        // Block first ids 0..896 step 128: 0 is one byte, the rest two.
        assert_eq!(bytes.len(), 1000 - 8 + 1 + 7 * 2 + table_len(1000));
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
        assert_eq!(Encoder::default().finish(&mut out).unwrap(), (0, 0));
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
                    // A change may still decode to some valid list (the index
                    // block checksum catches it); the codec must not panic or
                    // accept out-of-order or out-of-range ids.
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
    fn size_matches_the_layout() {
        // Two blocks of ids n * 200: block 0 = 1 + 127 * 2 bytes, block 1 =
        // varint(25_600) = 3 bytes, table 2 * 8 bytes.
        let ids: Vec<u32> = (0..129).map(|n| n * 200).collect();
        let mut bytes = Vec::new();
        encode(&ids, &mut bytes).unwrap();
        assert_eq!(bytes.len(), 1 + 127 * 2 + 3 + 16);
        // Up to one block: identical to plain delta varint.
        let short: Vec<u32> = (0..128).map(|n| n * 200).collect();
        let mut bytes = Vec::new();
        encode(&short, &mut bytes).unwrap();
        assert_eq!(bytes.len(), 1 + 127 * 2);
    }
}
