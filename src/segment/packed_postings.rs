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

/// Varint at `*at`; at most five bytes, value must fit in u32.
pub(crate) fn varint(bytes: &[u8], at: &mut usize) -> Result<u32> {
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

/// Largest encoded block: `BLOCK` varints of at most five bytes.
const BLOCK_BYTES: usize = BLOCK * 5;

/// Streaming writer of one posting. Buffers one block on the stack and
/// writes it with a single call; keeps the table of later blocks only, so a
/// short list never allocates.
pub(crate) struct Encoder {
    count: u32,
    last: u32,
    first: u32,
    /// Bytes of finished blocks already handed to the writer.
    written: u64,
    /// Entries of blocks after the first (the first is always `(first, 0)`).
    table: Vec<u8>,
    block: [u8; BLOCK_BYTES],
    used: usize,
}

impl Default for Encoder {
    fn default() -> Self {
        Self {
            count: 0,
            last: 0,
            first: 0,
            written: 0,
            table: Vec::new(),
            block: [0; BLOCK_BYTES],
            used: 0,
        }
    }
}

impl Encoder {
    #[inline]
    fn put(&mut self, mut value: u32) {
        while value >= 0x80 {
            self.block[self.used] = (value as u8) | 0x80;
            self.used += 1;
            value >>= 7;
        }
        self.block[self.used] = value as u8;
        self.used += 1;
    }
    fn flush(&mut self, out: &mut impl std::io::Write) -> Result<()> {
        out.write_all(&self.block[..self.used])?;
        self.written += self.used as u64;
        self.used = 0;
        Ok(())
    }
    pub(crate) fn push(&mut self, id: u32, out: &mut impl std::io::Write) -> Result<()> {
        if self.count > 0 && self.last >= id {
            return Err(Error::Invalid("packed posting needs increasing ids".into()));
        }
        if (self.count as usize).is_multiple_of(BLOCK) {
            if self.count == 0 {
                self.first = id;
            } else {
                self.flush(out)?;
                let offset = u32::try_from(self.written)
                    .map_err(|_| Error::Invalid("packed posting too large".into()))?;
                self.table.extend_from_slice(&id.to_le_bytes());
                self.table.extend_from_slice(&offset.to_le_bytes());
            }
            self.put(id);
        } else {
            self.put(id - self.last);
        }
        self.count = self
            .count
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("packed posting count".into()))?;
        self.last = id;
        Ok(())
    }
    /// Write the last block and the table (long lists only); returns
    /// (count, encoded bytes).
    pub(crate) fn finish(mut self, out: &mut impl std::io::Write) -> Result<(u32, u32)> {
        if self.count == 0 {
            return Ok((0, 0));
        }
        self.flush(out)?;
        let mut len = self.written;
        if self.count as usize > BLOCK {
            let mut head = [0u8; ENTRY];
            head[..4].copy_from_slice(&self.first.to_le_bytes());
            out.write_all(&head)?;
            out.write_all(&self.table)?;
            len += (ENTRY + self.table.len()) as u64;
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

/// Whether `id` is in a posting stored at `offset` (`len` bytes, `count`
/// ids), reading through `read`: short lists in one read, long lists by one
/// table read and one block read.
pub(crate) fn contains_at(
    mut read: impl FnMut(u64, &mut [u8]) -> Result<()>,
    offset: u64,
    len: u32,
    count: u32,
    limit: u32,
    id: u32,
) -> Result<bool> {
    let table = table_len(count);
    if count as usize <= BLOCK || (len as usize) <= 4 * table {
        let mut bytes = vec![0; len as usize];
        read(offset, &mut bytes)?;
        return View::new(&bytes, count, limit)?.contains(id);
    }
    if (len as usize) < table + blocks(count) {
        return Err(corrupt("header"));
    }
    let data_len = len as usize - table;
    let mut entries = vec![0; table];
    read(offset + data_len as u64, &mut entries)?;
    let entry = |b: usize| {
        let e = &entries[b * ENTRY..b * ENTRY + ENTRY];
        (
            u32::from_le_bytes(e[..4].try_into().unwrap()),
            u32::from_le_bytes(e[4..].try_into().unwrap()) as usize,
        )
    };
    let n = blocks(count);
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if entry(mid).0 <= id {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo == 0 {
        return Ok(false);
    }
    let b = lo - 1;
    let (first, start) = entry(b);
    let (next, end) = if b + 1 < n {
        let (next, end) = entry(b + 1);
        (Some(next), end)
    } else {
        (None, data_len)
    };
    if (b == 0 && start != 0) || start >= end || end > data_len || next.is_some_and(|x| x <= first)
    {
        return Err(corrupt("table bounds"));
    }
    let mut bytes = vec![0; end - start];
    read(offset + start as u64, &mut bytes)?;
    let mut found = false;
    walk_block(&bytes, Some(first), block_ids(count, b), next, limit, |x| {
        found = x == id;
        x < id
    })?;
    Ok(found)
}

/// Block table of a posting: (first id, byte offset) per block. A short list
/// has one block at offset 0 whose first id is not known until decoded.
pub(crate) fn read_table(
    mut read: impl FnMut(u64, &mut [u8]) -> Result<()>,
    offset: u64,
    len: u32,
    count: u32,
) -> Result<Vec<(u32, u32)>> {
    let table = table_len(count);
    if count == 0 || (len as usize) < table + blocks(count) {
        return Err(corrupt("header"));
    }
    if table == 0 {
        return Ok(vec![(0, 0)]);
    }
    let data_len = len as usize - table;
    let mut bytes = vec![0; table];
    read(offset + data_len as u64, &mut bytes)?;
    let entries: Vec<(u32, u32)> = bytes
        .as_chunks::<ENTRY>()
        .0
        .iter()
        .map(|e| {
            (
                u32::from_le_bytes(e[..4].try_into().unwrap()),
                u32::from_le_bytes(e[4..].try_into().unwrap()),
            )
        })
        .collect();
    let ordered = entries[0].1 == 0
        && entries
            .windows(2)
            .all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1)
        && (entries[entries.len() - 1].1 as usize) < data_len;
    if !ordered {
        return Err(corrupt("table order"));
    }
    Ok(entries)
}

/// Block that may hold `id`: the last whose first id is <= `id`.
pub(crate) fn block_for(table: &[(u32, u32)], count: u32, id: u32) -> Option<usize> {
    if count as usize <= BLOCK {
        return Some(0);
    }
    let after = table.partition_point(|e| e.0 <= id);
    after.checked_sub(1)
}

/// Decode block `b` of a posting into `out`, fully validated.
#[allow(clippy::too_many_arguments)]
pub(crate) fn read_block(
    mut read: impl FnMut(u64, &mut [u8]) -> Result<()>,
    offset: u64,
    len: u32,
    count: u32,
    table: &[(u32, u32)],
    b: usize,
    limit: u32,
    out: &mut Vec<u32>,
) -> Result<()> {
    let data_len = len as usize - table_len(count);
    if b >= table.len() || table.len() != blocks(count) {
        return Err(corrupt("block index"));
    }
    let start = table[b].1 as usize;
    let end = table.get(b + 1).map_or(data_len, |e| e.1 as usize);
    if start >= end || end > data_len {
        return Err(corrupt("table bounds"));
    }
    let mut bytes = vec![0; end - start];
    read(offset + start as u64, &mut bytes)?;
    let named = (count as usize > BLOCK).then_some(table[b].0);
    let next = table.get(b + 1).map(|e| e.0);
    out.clear();
    walk_block(&bytes, named, block_ids(count, b), next, limit, |id| {
        out.push(id);
        true
    })
}

/// One block's ids in order until `visit` returns false; a block read to its
/// end is fully validated (see `View::walk`).
fn walk_block(
    bytes: &[u8],
    named: Option<u32>,
    ids: usize,
    next: Option<u32>,
    limit: u32,
    mut visit: impl FnMut(u32) -> bool,
) -> Result<()> {
    let mut at = 0;
    let mut id = varint(bytes, &mut at)?;
    if named.is_some_and(|named| named != id) || id >= limit {
        return Err(corrupt("block first id"));
    }
    if !visit(id) {
        return Ok(());
    }
    for _ in 1..ids {
        let gap = varint(bytes, &mut at)?;
        id = id
            .checked_add(gap)
            .filter(|&id| gap > 0 && id < limit)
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

/// Sequential reader of one posting through a small window. It decodes the
/// blocks in order and ignores the table, which only serves random access;
/// ids are validated (block starts, positive gaps, slot limit) and the data
/// must end exactly at the table.
pub(crate) struct Stream {
    offset: u64,
    data_end: u64,
    count: u32,
    consumed: u32,
    previous: Option<u32>,
    window: Vec<u8>,
    start: u64,
    filled: usize,
}

const STREAM_WINDOW: usize = 4096;

impl Stream {
    pub(crate) fn new(offset: u64, len: u32, count: u32) -> Result<Self> {
        let table = table_len(count) as u64;
        if count == 0 || u64::from(len) < table + blocks(count) as u64 {
            return Err(corrupt("header"));
        }
        Ok(Self {
            offset,
            data_end: offset + u64::from(len) - table,
            count,
            consumed: 0,
            previous: None,
            window: vec![0; STREAM_WINDOW.min(len as usize)],
            start: offset,
            filled: 0,
        })
    }
    pub(crate) fn next(
        &mut self,
        mut read: impl FnMut(u64, &mut [u8]) -> Result<()>,
        limit: u32,
    ) -> Result<Option<u32>> {
        if self.consumed == self.count {
            if self.offset != self.data_end {
                return Err(corrupt("length"));
            }
            return Ok(None);
        }
        let left = self.data_end.saturating_sub(self.offset);
        if left == 0 {
            return Err(corrupt("length"));
        }
        let want = left.min(5);
        if self.offset < self.start || self.offset + want > self.start + self.filled as u64 {
            let n = left.min(self.window.len() as u64) as usize;
            read(self.offset, &mut self.window[..n])?;
            self.start = self.offset;
            self.filled = n;
        }
        let from = (self.offset - self.start) as usize;
        let mut at = 0;
        let value = varint(&self.window[from..self.filled], &mut at)?;
        self.offset += at as u64;
        let id = if (self.consumed as usize).is_multiple_of(BLOCK) {
            if self.previous.is_some_and(|p| p >= value) {
                return Err(corrupt("block order"));
            }
            value
        } else {
            self.previous
                .filter(|_| value > 0)
                .and_then(|p| p.checked_add(value))
                .ok_or_else(|| corrupt("gap"))?
        };
        if id >= limit {
            return Err(corrupt("slot bounds"));
        }
        self.previous = Some(id);
        self.consumed += 1;
        Ok(Some(id))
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
    fn block_buffered_encoder_matches_a_per_id_reference() {
        fn put_varint(out: &mut Vec<u8>, mut value: u32) {
            while value >= 0x80 {
                out.push((value as u8) | 0x80);
                value >>= 7;
            }
            out.push(value as u8);
        }
        // Reference: the layout written id by id, as the module doc says.
        fn reference(ids: &[u32]) -> Vec<u8> {
            let mut out = Vec::new();
            let mut table = Vec::new();
            for (n, &id) in ids.iter().enumerate() {
                if n % BLOCK == 0 {
                    table.extend_from_slice(&id.to_le_bytes());
                    table.extend_from_slice(&(out.len() as u32).to_le_bytes());
                    put_varint(&mut out, id);
                } else {
                    put_varint(&mut out, id - ids[n - 1]);
                }
            }
            if ids.len() > BLOCK {
                out.extend_from_slice(&table);
            }
            out
        }
        for count in [1usize, 2, 127, 128, 129, 255, 256, 257, 1_000, 5_000] {
            for step in [1u32, 200, 70_000, 600_000] {
                let ids: Vec<u32> = (0..count as u32).map(|n| 3 + n * step).collect();
                let mut bytes = Vec::new();
                encode(&ids, &mut bytes).unwrap();
                assert_eq!(bytes, reference(&ids), "count {count} step {step}");
            }
        }
        // Ids spread over the whole u32 range (four-byte gaps, five-byte heads).
        let ids: Vec<u32> = (0..129u32).map(|n| n * (u32::MAX / 200)).collect();
        let mut bytes = Vec::new();
        encode(&ids, &mut bytes).unwrap();
        assert_eq!(bytes, reference(&ids));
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

#[cfg(test)]
mod disk_tests {
    use super::*;

    fn reader(bytes: &[u8]) -> impl FnMut(u64, &mut [u8]) -> Result<()> + '_ {
        move |at, out| {
            let data = bytes
                .get(at as usize..at as usize + out.len())
                .ok_or_else(|| corrupt("cut"))?;
            out.copy_from_slice(data);
            Ok(())
        }
    }

    #[test]
    fn table_and_block_reads_cover_every_id_once() {
        for len in [1usize, 128, 129, 1000] {
            let ids: Vec<u32> = (0..len as u32).map(|n| n * 5 + 2).collect();
            let mut bytes = vec![1u8; 11];
            let offset = bytes.len() as u64;
            encode(&ids, &mut bytes).unwrap();
            let encoded = (bytes.len() as u64 - offset) as u32;
            let limit = ids[ids.len() - 1] + 1;
            let table = read_table(reader(&bytes), offset, encoded, len as u32).unwrap();
            let mut all = Vec::new();
            let mut block = Vec::new();
            for b in 0..table.len() {
                read_block(
                    reader(&bytes),
                    offset,
                    encoded,
                    len as u32,
                    &table,
                    b,
                    limit,
                    &mut block,
                )
                .unwrap();
                all.extend_from_slice(&block);
            }
            assert_eq!(all, ids);
            for probe in 0..limit + 2 {
                let found = block_for(&table, len as u32, probe).is_some_and(|b| {
                    read_block(
                        reader(&bytes),
                        offset,
                        encoded,
                        len as u32,
                        &table,
                        b,
                        limit,
                        &mut block,
                    )
                    .unwrap();
                    block.binary_search(&probe).is_ok()
                });
                assert_eq!(
                    found,
                    ids.binary_search(&probe).is_ok(),
                    "len {len} probe {probe}"
                );
            }
            // A table entry moved out of order is corrupt.
            if table.len() > 1 {
                let mut bad = bytes.clone();
                let at = offset as usize + encoded as usize - table_len(len as u32);
                for i in 0..8 {
                    bad.swap(at + i, at + 8 + i);
                }
                assert!(read_table(reader(&bad), offset, encoded, len as u32).is_err());
            }
        }
    }

    #[test]
    fn disk_contains_and_stream_match_the_list() {
        for len in [1usize, 5, 128, 129, 700, 5000] {
            let ids: Vec<u32> = (0..len as u32).map(|n| n * 7 + (n % 3)).collect();
            let mut bytes = vec![9u8; 33];
            let offset = bytes.len() as u64;
            encode(&ids, &mut bytes).unwrap();
            let encoded = (bytes.len() as u64 - offset) as u32;
            bytes.extend_from_slice(&[7u8; 20]);
            let limit = ids[ids.len() - 1] + 1;
            let mut stream = Stream::new(offset, encoded, len as u32).unwrap();
            let mut out = Vec::new();
            while let Some(id) = stream.next(reader(&bytes), limit).unwrap() {
                out.push(id);
            }
            assert_eq!(out, ids);
            for probe in (0..limit + 3).step_by(5) {
                assert_eq!(
                    contains_at(reader(&bytes), offset, encoded, len as u32, limit, probe).unwrap(),
                    ids.binary_search(&probe).is_ok(),
                    "len {len} probe {probe}"
                );
            }
            // A wrong length or count is corrupt, never a panic.
            for (bad_len, bad_count) in [(encoded - 1, len as u32), (encoded, len as u32 + 1)] {
                let Ok(mut stream) = Stream::new(offset, bad_len, bad_count) else {
                    continue;
                };
                let mut result = Ok(Some(0));
                while let Ok(Some(_)) = result {
                    result = stream.next(reader(&bytes), limit);
                }
                assert!(result.is_err());
            }
        }
    }
}
