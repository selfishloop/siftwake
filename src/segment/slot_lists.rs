//! The slot list of one word in the word dictionary (`words.rs`).
//!
//! A word of one document stores its slot alone, as a varint that takes the
//! whole list. Any other list starts with its count, which never does. Then
//! come the slots, each as its distance from the lowest it can be: 0, or one
//! above the slot before. Fewer than `BLOCKED` slots are varints. More are
//! split into blocks of `BLOCK`, each with the smallest of three forms, named
//! by its first byte:
//!
//! - up to 32: every distance in that many bits, packed;
//! - `VARINTS`;
//! - `BITSET`: the length in bits less one, and a bit for each slot from the
//!   lowest to the last.
//!
//! A list of more than `BLOCK` slots takes more than `BLOCK` bytes, so its
//! length says that it has several blocks.
use super::counts::BLOCK;
use super::{Error, Result};

const BLOCKED: usize = 16;
const VARINTS: u8 = 33;
const BITSET: u8 = 34;

fn corrupt() -> Error {
    Error::Corrupt("word dictionary slot list".into())
}
fn put_varint(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}
fn varint_len(value: u32) -> usize {
    (32 - (value | 1).leading_zeros()).div_ceil(7) as usize
}
#[inline(always)]
fn varint(bytes: &[u8], at: &mut usize) -> Result<u32> {
    let mut value = 0u64;
    for shift in (0..35).step_by(7) {
        let b = *bytes.get(*at).ok_or_else(corrupt)?;
        *at += 1;
        value |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return u32::try_from(value).map_err(|_| corrupt());
        }
    }
    Err(corrupt())
}

/// Encodes one list after the other; the buffers are kept.
#[derive(Default)]
pub(super) struct Writer {
    /// The last list.
    pub(super) bytes: Vec<u8>,
    /// Where each of its blocks starts.
    pub(super) starts: Vec<u32>,
}
impl Writer {
    /// `slots` ascend and are not empty.
    pub(super) fn put(&mut self, slots: &[u32]) {
        self.encode(slots, false);
        if slots.len() > BLOCK && self.bytes.len() <= BLOCK {
            self.encode(slots, true);
        }
    }
    fn encode(&mut self, slots: &[u32], varints: bool) {
        self.bytes.clear();
        self.starts.clear();
        if let [slot] = slots {
            self.starts.push(0);
            put_varint(&mut self.bytes, *slot);
            return;
        }
        put_varint(&mut self.bytes, slots.len() as u32);
        let mut low = 0;
        for block in slots.chunks(BLOCK) {
            self.starts.push(self.bytes.len() as u32);
            let mut distances = [0u32; BLOCK];
            let (mut all, mut separate, mut next) = (0, 0, low);
            for (d, &slot) in distances.iter_mut().zip(block) {
                *d = slot - next;
                next = slot.wrapping_add(1);
                all |= *d;
                separate += varint_len(*d);
            }
            let distances = &distances[..block.len()];
            let last = block[block.len() - 1] - low;
            if slots.len() >= BLOCKED {
                let width = (32 - all.leading_zeros()) as usize;
                let packed = (width * block.len()).div_ceil(8);
                let bitset = varint_len(last) + last as usize / 8 + 1;
                if !varints && bitset < packed && bitset < separate {
                    self.bytes.push(BITSET);
                    put_varint(&mut self.bytes, last);
                    let at = self.bytes.len();
                    self.bytes.resize(at + last as usize / 8 + 1, 0);
                    for slot in block {
                        let bit = (slot - low) as usize;
                        self.bytes[at + bit / 8] |= 1 << (bit % 8);
                    }
                    low = next;
                    continue;
                }
                if !varints && packed <= separate {
                    self.bytes.push(width as u8);
                    pack(distances, width, &mut self.bytes);
                    low = next;
                    continue;
                }
                self.bytes.push(VARINTS);
            }
            for &d in distances {
                put_varint(&mut self.bytes, d);
            }
            low = next;
        }
    }
}
fn pack(values: &[u32], width: usize, out: &mut Vec<u8>) {
    let (mut held, mut bits) = (0u64, 0);
    for &v in values {
        held |= u64::from(v) << bits;
        bits += width;
        while bits >= 8 {
            out.push(held as u8);
            held >>= 8;
            bits -= 8;
        }
    }
    if bits > 0 {
        out.push(held as u8);
    }
}

/// `bytes` with zeros after them, for reads past their end. Longer ones,
/// which no block has, are cut.
#[inline(always)]
fn pad<const N: usize>(bytes: &[u8]) -> [u8; N] {
    let mut padded = [0; N];
    let len = bytes.len().min(N);
    padded[..len].copy_from_slice(&bytes[..len]);
    padded
}
#[inline(always)]
fn eight_bytes(padded: &[u8], at: usize) -> u64 {
    let eight = padded.get(at..).and_then(|b| b.first_chunk());
    eight.map_or(0, |b| u64::from_le_bytes(*b))
}
/// Eight packed values of `W` bits, fewer than 8, to a byte each.
#[inline(always)]
fn spread<const W: usize>(word: u64) -> u64 {
    let four = (1u64 << (4 * W)) - 1;
    let word = (word & four) | (word >> (4 * W) & four) << 32;
    let two = ((1u64 << (2 * W)) - 1) * 0x1_0000_0001;
    let word = (word & two) | (word >> (2 * W) & two) << 16;
    let one = ((1u64 << W) - 1) * 0x1_0001_0001_0001;
    (word & one) | (word >> W & one) << 8
}
/// The places of the bits set in each byte, in order.
static BITS: [[u8; 8]; 256] = {
    let mut all = [[0; 8]; 256];
    let mut byte = 0;
    while byte < 256 {
        let (mut bit, mut n) = (0, 0);
        while bit < 8 {
            if byte >> bit & 1 == 1 {
                all[byte][n] = bit;
                n += 1;
            }
            bit += 1;
        }
        byte += 1;
    }
    all
};

/// The count of a list of `len` bytes from its first ones (5, or all), and
/// where its slots start.
pub(super) fn count(head: &[u8], len: u64) -> Result<(usize, usize)> {
    let mut at = 0;
    let first = varint(head, &mut at)?;
    if at as u64 == len {
        return Ok((1, 0));
    }
    // The densest blocks take over a byte for 128 slots.
    if first < 2 || u64::from(first) > len * BLOCK as u64 {
        return Err(corrupt());
    }
    Ok((first as usize, at))
}

/// Longest bit set that is looked into as it is, in words.
const WORDS: usize = 17;
/// A block that is a bit set: whether it has a slot shows without decoding it.
pub(super) struct Set {
    low: u32,
    words: [u64; WORDS],
    /// Slots before each word.
    before: [u16; WORDS],
}
impl Set {
    /// `None` for a block of another form. `slots` are in the block, up to
    /// `last`; `bytes` are all of it.
    pub(super) fn new(
        bytes: &[u8],
        count: usize,
        low: u32,
        slots: usize,
        last: u32,
    ) -> Result<Option<Self>> {
        if count < BLOCKED || bytes.first() != Some(&BITSET) {
            return Ok(None);
        }
        let mut at = 1;
        let highest = varint(bytes, &mut at)?;
        let set = bytes.get(at..).unwrap_or_default();
        if set.len() > WORDS * 8 {
            return Ok(None);
        }
        let padded: [u8; WORDS * 8] = pad(set);
        let mut all = Self {
            low,
            words: [0; WORDS],
            before: [0; WORDS],
        };
        let mut found = 0;
        let words = all.words.iter_mut().zip(&mut all.before);
        for ((word, before), eight) in words.zip(padded.as_chunks::<8>().0) {
            *word = u64::from_le_bytes(*eight);
            *before = found;
            found += word.count_ones() as u16;
        }
        let ends = u64::from(low) + u64::from(highest) == u64::from(last)
            && set.len() == highest as usize / 8 + 1
            && all.words[highest as usize / 64] >> (highest % 64) == 1;
        if usize::from(found) != slots || !ends {
            return Err(corrupt());
        }
        Ok(Some(all))
    }
    /// The place of `slot` in the block.
    #[inline(always)]
    pub(super) fn place(&self, slot: u32) -> Option<usize> {
        let bit = slot.checked_sub(self.low)? as usize;
        let word = *self.words.get(bit / 64)?;
        if word >> (bit % 64) & 1 == 0 {
            return None;
        }
        let below = (word & ((1 << (bit % 64)) - 1)).count_ones() as usize;
        Some(usize::from(self.before[bit / 64]) + below)
    }
}

/// The slots of one block, which fill `out`, of a list of `count`, from the
/// lowest slot it can hold; the bytes read. The slots ascend.
pub(super) fn read_block(bytes: &[u8], count: usize, low: u32, out: &mut [u32]) -> Result<usize> {
    let (form, mut at) = if count < BLOCKED {
        (VARINTS, 0)
    } else {
        (*bytes.first().ok_or_else(corrupt)?, 1)
    };
    // The lowest the next slot can be.
    let next = match form {
        0..=32 => {
            let len = (usize::from(form) * out.len()).div_ceil(8);
            let packed = bytes.get(at..at + len).ok_or_else(corrupt)?;
            at += len;
            unpack(packed, form.into(), low.into(), out)
        }
        VARINTS => {
            let mut next = u64::from(low);
            for eight in out.chunks_mut(8) {
                // Mostly eight distances of one byte.
                if let (Ok(eight), Some(short)) = (
                    <&mut [u32; 8]>::try_from(&mut *eight),
                    bytes.get(at..).and_then(|b| b.first_chunk::<8>()),
                ) && u64::from_le_bytes(*short) & 0x8080_8080_8080_8080 == 0
                {
                    for (out, &d) in eight.iter_mut().zip(short) {
                        next += u64::from(d) + 1;
                        *out = (next - 1) as u32;
                    }
                    at += 8;
                    continue;
                }
                for out in eight {
                    next += u64::from(varint(bytes, &mut at)?) + 1;
                    *out = (next - 1) as u32;
                }
            }
            next
        }
        BITSET => {
            let last = varint(bytes, &mut at)?;
            let len = last as usize / 8 + 1;
            let set = bytes.get(at..at + len).ok_or_else(corrupt)?;
            at += len;
            // Every byte writes eight places, of which its bits are kept.
            let mut places = [0u32; BLOCK + 8];
            let (mut found, mut first) = (0, low);
            for &byte in set {
                let eight = places
                    .get_mut(found..)
                    .and_then(|p| p.first_chunk_mut::<8>());
                let bits = &BITS[usize::from(byte)];
                *eight.ok_or_else(corrupt)? =
                    std::array::from_fn(|n| first.wrapping_add(bits[n].into()));
                found += byte.count_ones() as usize;
                first = first.wrapping_add(8);
            }
            let next = u64::from(low) + u64::from(last) + 1;
            if found != out.len() || places[found - 1] != (next - 1) as u32 {
                return Err(corrupt());
            }
            out.copy_from_slice(&places[..found]);
            next
        }
        _ => return Err(corrupt()),
    };
    // Slots only grow: the last one bounds them all.
    if next > u64::from(u32::MAX) + 1 {
        return Err(corrupt());
    }
    Ok(at)
}
/// Slots from distances packed in `width` bits; the lowest slot after them.
fn unpack(packed: &[u8], width: usize, mut next: u64, out: &mut [u32]) -> u64 {
    match width {
        0 => return narrow::<0>(packed, next, out),
        1 => return narrow::<1>(packed, next, out),
        2 => return narrow::<2>(packed, next, out),
        3 => return narrow::<3>(packed, next, out),
        4 => return narrow::<4>(packed, next, out),
        5 => return narrow::<5>(packed, next, out),
        6 => return narrow::<6>(packed, next, out),
        7 => return narrow::<7>(packed, next, out),
        _ => {}
    }
    let padded: [u8; BLOCK * 4 + 8] = pad(packed);
    let mask = (1u64 << width) - 1;
    for (n, out) in out.iter_mut().enumerate() {
        let bit = n * width;
        next += (eight_bytes(&padded, bit / 8) >> (bit % 8) & mask) + 1;
        *out = (next - 1) as u32;
    }
    next
}
/// `unpack` for `W` below 8: eight distances are one read.
fn narrow<const W: usize>(packed: &[u8], mut next: u64, out: &mut [u32]) -> u64 {
    let (eights, rest) = out.as_chunks_mut::<8>();
    let whole = eights.len();
    let padded: [u8; BLOCK + 8] = pad(packed);
    let distances = |n: usize| spread::<W>(eight_bytes(&padded, n * W));
    for (n, out) in eights.iter_mut().enumerate() {
        let distances = distances(n);
        if W <= 5 {
            // The sums of eight distances fit in bytes.
            let sums = distances.wrapping_mul(0x0101_0101_0101_0101).to_le_bytes();
            let first = next as u32;
            *out = std::array::from_fn(|n| {
                first
                    .wrapping_add(u32::from(sums[n]))
                    .wrapping_add(n as u32)
            });
            next += u64::from(sums[7]) + 8;
        } else {
            for (out, distance) in out.iter_mut().zip(distances.to_le_bytes()) {
                next += u64::from(distance) + 1;
                *out = (next - 1) as u32;
            }
        }
    }
    for (out, distance) in rest.iter_mut().zip(distances(whole).to_le_bytes()) {
        next += u64::from(distance) + 1;
        *out = (next - 1) as u32;
    }
    next
}

/// Appends the slots of a whole list, all below `limit`.
pub(super) fn read(bytes: &[u8], limit: u64, out: &mut Vec<u32>) -> Result<()> {
    let (count, mut at) = count(bytes, bytes.len() as u64)?;
    if count as u64 > limit {
        return Err(corrupt());
    }
    let start = out.len();
    out.resize(start + count, 0);
    let mut low = 0;
    for block in out[start..].chunks_mut(BLOCK) {
        at += read_block(&bytes[at..], count, low, block)?;
        let last = block[block.len() - 1];
        if u64::from(last) >= limit {
            return Err(corrupt());
        }
        low = last.saturating_add(1);
    }
    if at != bytes.len() {
        return Err(corrupt());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lists of every length around the borders, with gaps of every width,
    /// alike and mixed.
    fn lists() -> Vec<Vec<u32>> {
        let mut state = 7u64;
        let mut random = move || {
            state = state.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(11);
            (state >> 33) as u32
        };
        let mut lists = vec![vec![0], vec![127], vec![128], vec![u32::MAX]];
        lists.push(vec![0, u32::MAX]);
        for count in [2, 3, 15, 16, 17, 127, 128, 129, 130, 256, 257, 700] {
            for width in 0..22 {
                for odd in [0, 1, 9] {
                    let mut next = random() % 300;
                    let list = (0..count).map(|n| {
                        let wide = odd != 0 && n % 40 == odd;
                        let width = if wide { 22 } else { width };
                        let slot = next + random() % (1 << width);
                        next = slot + 1;
                        slot
                    });
                    lists.push(list.collect());
                }
            }
        }
        lists
    }

    #[test]
    fn lists_read_back_whole_and_by_block_and_refuse_every_cut() {
        let (mut writer, mut forms) = (Writer::default(), std::collections::BTreeSet::new());
        let mut sets = 0;
        for list in lists() {
            writer.put(&list);
            let bytes = &writer.bytes;
            let limit = u64::from(*list.last().unwrap()) + 1;
            let mut out = vec![9];
            read(bytes, limit, &mut out).unwrap();
            assert_eq!(out[1..], list);
            assert!(read(bytes, limit - 1, &mut out).is_err());
            assert!(list.len() <= BLOCK || bytes.len() > BLOCK);
            let head = &bytes[..bytes.len().min(5)];
            let (count, start) = count(head, bytes.len() as u64).unwrap();
            assert_eq!((count, start), (list.len(), writer.starts[0] as usize));
            assert_eq!(writer.starts.len(), list.len().div_ceil(BLOCK));
            for (n, want) in list.chunks(BLOCK).enumerate() {
                let from = writer.starts[n] as usize;
                let to = writer
                    .starts
                    .get(n + 1)
                    .map_or(bytes.len(), |s| *s as usize);
                let low = n
                    .checked_sub(1)
                    .map_or(0, |n| list[n * BLOCK + BLOCK - 1] + 1);
                let mut got = vec![0; want.len()];
                let read = read_block(&bytes[from..to], count, low, &mut got).unwrap();
                assert_eq!((read, got.as_slice()), (to - from, want));
                if count >= BLOCKED {
                    forms.insert(bytes[from]);
                }
                let (block, last) = (&bytes[from..to], want[want.len() - 1]);
                let set = Set::new(block, count, low, want.len(), last).unwrap();
                sets += usize::from(set.is_some());
                if let Some(set) = set {
                    assert_eq!(bytes[from], BITSET);
                    for slot in low.saturating_sub(2)..last.saturating_add(70) {
                        assert_eq!(set.place(slot), want.binary_search(&slot).ok());
                    }
                    assert_eq!(set.place(u32::MAX), None);
                    for cut in 0..block.len() {
                        let cut = Set::new(&block[..cut], count, low, want.len(), last);
                        assert!(!matches!(cut, Ok(Some(_))));
                    }
                    assert!(Set::new(block, count, low, want.len() + 1, last).is_err());
                    assert!(Set::new(block, count, low, want.len(), last + 1).is_err());
                }
            }
            for cut in 0..bytes.len() {
                let mut out = Vec::new();
                // The start of a longer list may be a whole slot of its own.
                if read(&bytes[..cut], limit, &mut out).is_ok() {
                    assert_eq!((out.len(), cut), (1, start), "{list:?}");
                }
            }
        }
        assert!(forms.contains(&0) && forms.contains(&VARINTS) && forms.contains(&BITSET));
        assert!(forms.len() > 15 && sets > 10, "{forms:?} {sets}");
    }

    #[test]
    fn damaged_lists_stay_in_bounds_and_in_order() {
        let mut writer = Writer::default();
        for list in lists().iter().step_by(5) {
            writer.put(list);
            let limit = u64::from(*list.last().unwrap()) + 1;
            for at in (0..writer.bytes.len()).step_by(1 + writer.bytes.len() / 60) {
                for flip in [1u8, 2, 0x20, 0x80, 0xff] {
                    let mut bytes = writer.bytes.clone();
                    bytes[at] ^= flip;
                    let mut out = Vec::new();
                    if read(&bytes, limit, &mut out).is_ok() {
                        assert!(out.is_sorted_by(|a, b| a < b));
                        assert!(out.iter().all(|&s| u64::from(s) < limit));
                    }
                }
            }
        }
    }
}
