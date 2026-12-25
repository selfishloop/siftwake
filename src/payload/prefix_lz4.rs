//! LZ4 block decoding with the run dictionary placed before the output.
//!
//! `lz4_flex` decodes dictionary blocks on a slow path: every match that
//! reaches into the dictionary leaves its fast loop. Here the dictionary is
//! the first part of one buffer and the document is decoded right after it,
//! so a dictionary match is an ordinary back reference. The buffer is kept
//! per thread and refilled only when the dictionary changes.

use std::cell::RefCell;

/// Bytes after the decoded end that the fast path may overwrite.
const SLACK: usize = 32;

/// Decodes an LZ4 block of `raw` bytes into `buffer[start..start + raw]`;
/// `buffer[..start]` is the dictionary. `buffer` must hold `start + raw +
/// SLACK` bytes. `None` for any malformed block, never a panic.
pub(super) fn decode(input: &[u8], buffer: &mut [u8], start: usize, raw: usize) -> Option<()> {
    let end = start.checked_add(raw)?;
    if buffer.len() < end.checked_add(SLACK)? {
        return None;
    }
    let (mut i, mut o) = (0usize, start);
    // Fast path: 16 literal bytes and the 2-byte offset readable, and a 16
    // byte literal and an 18 byte match writable (inside `SLACK`).
    let safe_in = input.len().saturating_sub(18);
    let safe_out = end.saturating_sub(2);
    loop {
        let token = *input.get(i)?;
        i += 1;
        let (lit, code) = ((token >> 4) as usize, (token & 15) as usize);
        if lit < 15 && code < 15 && i <= safe_in && o + lit < safe_out {
            let src: &[u8; 16] = input[i..i + 16].try_into().unwrap();
            buffer[o..o + 16].copy_from_slice(src);
            i += lit;
            o += lit;
            let off = u16::from_le_bytes([input[i], input[i + 1]]) as usize;
            i += 2;
            let ml = code + 4;
            if off == 0 || off > o || o + ml > end {
                return None;
            }
            let from = o - off;
            if off >= 18 {
                let (done, rest) = buffer.split_at_mut(o);
                let src: &[u8; 18] = done[from..from + 18].try_into().unwrap();
                rest[..18].copy_from_slice(src);
            } else {
                for k in 0..ml {
                    buffer[o + k] = buffer[from + k];
                }
            }
            o += ml;
            continue;
        }
        let mut lit = lit;
        if lit == 15 {
            loop {
                let b = *input.get(i)?;
                i += 1;
                lit = lit.checked_add(b as usize)?;
                if b != 255 {
                    break;
                }
            }
        }
        if lit > end - o {
            return None;
        }
        buffer[o..o + lit].copy_from_slice(input.get(i..i.checked_add(lit)?)?);
        i += lit;
        o += lit;
        if i == input.len() {
            break;
        }
        let off = u16::from_le_bytes([*input.get(i)?, *input.get(i + 1)?]) as usize;
        i += 2;
        let mut ml = code + 4;
        if code == 15 {
            loop {
                let b = *input.get(i)?;
                i += 1;
                ml = ml.checked_add(b as usize)?;
                if b != 255 {
                    break;
                }
            }
        }
        if off == 0 || off > o || ml > end - o {
            return None;
        }
        let from = o - off;
        if off >= ml {
            let (done, rest) = buffer.split_at_mut(o);
            rest[..ml].copy_from_slice(&done[from..from + ml]);
        } else {
            for k in 0..ml {
                buffer[o + k] = buffer[from + k];
            }
        }
        o += ml;
    }
    (o == end).then_some(())
}

/// A buffer that keeps a run dictionary at its front and decodes documents
/// right after it, so a decoded document can be lent without copying.
#[derive(Default)]
pub(crate) struct Prefixed {
    /// Identity of the dictionary at the front of `buffer`: address, CRC
    /// and length (`Dict`s live in an `Arc` while their run is open).
    key: Option<(usize, u32, usize)>,
    /// Length of the dictionary at the front (0 without one).
    start: usize,
    buffer: Vec<u8>,
}

impl Prefixed {
    pub(crate) const fn new() -> Self {
        Self {
            key: None,
            start: 0,
            buffer: Vec::new(),
        }
    }

    /// Room for `raw` decoded bytes after the dictionary (plus `SLACK`).
    fn reserve(&mut self, raw: usize) {
        // Large documents should not pin their size.
        if self.buffer.capacity() > self.start + 1024 * 1024 && raw < 64 * 1024 {
            self.buffer.truncate(self.start);
            self.buffer.shrink_to(self.start + 64 * 1024);
        }
        self.buffer.resize(self.start + raw + SLACK, 0);
    }

    /// Decodes `input` (`raw` bytes) against `dict`; the result borrows
    /// this buffer.
    pub(super) fn decode_with_dict(
        &mut self,
        input: &[u8],
        dict: &[u8],
        dict_crc: u32,
        raw: usize,
    ) -> Option<&[u8]> {
        let key = (dict.as_ptr() as usize, dict_crc, dict.len());
        if self.key != Some(key) {
            self.key = None;
            self.buffer.clear();
            self.buffer.extend_from_slice(dict);
            self.start = dict.len();
            self.key = Some(key);
        }
        self.reserve(raw);
        decode(input, &mut self.buffer, self.start, raw)?;
        Some(&self.buffer[self.start..self.start + raw])
    }

    /// A slot of `raw` bytes after the kept dictionary, for a block that
    /// needs no dictionary.
    pub(super) fn plain_slot(&mut self, raw: usize) -> &mut [u8] {
        self.reserve(raw);
        &mut self.buffer[self.start..self.start + raw]
    }

    pub(super) fn plain(&self, raw: usize) -> &[u8] {
        &self.buffer[self.start..self.start + raw]
    }
}

thread_local! {
    static PREFIXED: RefCell<Prefixed> = const { RefCell::new(Prefixed::new()) };
}

/// Decodes `input` (`raw` bytes) with `dict` into `out` through a buffer
/// kept per thread. `dict_crc` names the dictionary with its address and
/// length.
pub(super) fn decode_with_dict(
    input: &[u8],
    dict: &[u8],
    dict_crc: u32,
    raw: usize,
    out: &mut Vec<u8>,
) -> Option<()> {
    lend_with_dict(input, dict, dict_crc, raw, |body| {
        out.clear();
        out.extend_from_slice(body);
    })
}
/// `decode_with_dict` that lends the bytes; `take` must not decode others.
pub(super) fn lend_with_dict<T>(
    input: &[u8],
    dict: &[u8],
    dict_crc: u32,
    raw: usize,
    take: impl FnOnce(&[u8]) -> T,
) -> Option<T> {
    PREFIXED.with(|cell| {
        let mut state = cell.borrow_mut();
        state.decode_with_dict(input, dict, dict_crc, raw).map(take)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small deterministic generator (xorshift).
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    fn text(rng: &mut Rng, len: usize) -> Vec<u8> {
        const WORDS: &[&str] = &[
            "belge ",
            "arama ",
            "motor ",
            "sözlük ",
            "ve ",
            "bir ",
            "olduğu ",
            "için ",
            "şehir ",
            "yıl ",
            "{\"k\":",
            "1923 ",
            "\n",
            "Türkiye ",
        ];
        let mut out = Vec::with_capacity(len + 16);
        while out.len() < len {
            match rng.below(10) {
                0 => out.push(rng.below(256) as u8),
                1 => {
                    // A run of one byte: overlapping matches.
                    let b = rng.below(256) as u8;
                    out.extend(std::iter::repeat_n(b, 1 + rng.below(300)));
                }
                _ => out.extend_from_slice(WORDS[rng.below(WORDS.len())].as_bytes()),
            }
        }
        out.truncate(len);
        out
    }

    fn decode_alone(input: &[u8], dict: &[u8], raw: usize) -> Option<Vec<u8>> {
        let mut buffer = dict.to_vec();
        buffer.resize(dict.len() + raw + SLACK, 0);
        decode(input, &mut buffer, dict.len(), raw)?;
        Some(buffer[dict.len()..dict.len() + raw].to_vec())
    }

    #[test]
    fn decodes_what_lz4_flex_encodes_with_and_without_a_dictionary() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for round in 0..3000 {
            let dict = if round % 3 == 0 {
                Vec::new()
            } else {
                {
                    let n = 1 + rng.below(64 * 1024);
                    text(&mut rng, n)
                }
            };
            let len = match round % 5 {
                0 => rng.below(40),
                1 => 128 + rng.below(4096),
                _ => rng.below(70_000),
            };
            let mut doc = text(&mut rng, len);
            if !dict.is_empty() && rng.below(2) == 0 && doc.len() > 64 {
                // Splice dictionary text in, so matches reach into it.
                let at = rng.below(dict.len());
                let n = (dict.len() - at).min(rng.below(doc.len()));
                let to = rng.below(doc.len() - n + 1);
                doc[to..to + n].copy_from_slice(&dict[at..at + n]);
            }
            let packed = lz4_flex::block::compress_with_dict(&doc, &dict);
            assert_eq!(
                decode_alone(&packed, &dict, doc.len()).as_deref(),
                Some(&doc[..]),
                "round {round}"
            );
            let mut out = Vec::new();
            decode_with_dict(&packed, &dict, round as u32, doc.len(), &mut out).unwrap();
            assert_eq!(out, doc, "round {round} through the thread buffer");
        }
    }

    #[test]
    fn decodes_what_the_prepared_dictionary_encoder_writes() {
        let mut rng = Rng(0x5151_aaaa_0f0f_3c3c);
        for round in 0..300 {
            let dict = {
                let n = 4 + rng.below(64 * 1024 - 4);
                text(&mut rng, n)
            };
            let mut encoder = super::super::dict_lz4::DictEncoder::new(&dict);
            for _ in 0..6 {
                let len = rng.below(70_000);
                let mut doc = text(&mut rng, len);
                if doc.len() > 64 {
                    let at = rng.below(dict.len());
                    let n = (dict.len() - at).min(rng.below(doc.len()));
                    let to = rng.below(doc.len() - n + 1);
                    doc[to..to + n].copy_from_slice(&dict[at..at + n]);
                }
                let mut block = Vec::new();
                assert!(encoder.compress(&doc, usize::MAX / 2, &mut block));
                assert_eq!(
                    decode_alone(&block, &dict, doc.len()).as_deref(),
                    Some(&doc[..]),
                    "round {round}"
                );
            }
        }
    }

    #[test]
    fn malformed_blocks_are_rejected_without_panicking() {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        let dict = text(&mut rng, 8 * 1024);
        for round in 0..20_000 {
            let doc = {
                let n = 1 + rng.below(3000);
                text(&mut rng, n)
            };
            let mut packed = lz4_flex::block::compress_with_dict(&doc, &dict);
            let raw = match rng.below(4) {
                0 => doc.len() + rng.below(10),
                1 => doc.len().saturating_sub(rng.below(10)),
                _ => doc.len(),
            };
            match rng.below(4) {
                0 => packed.truncate(rng.below(packed.len() + 1)),
                1 => {
                    for _ in 0..1 + rng.below(4) {
                        let at = rng.below(packed.len());
                        packed[at] = rng.below(256) as u8;
                    }
                }
                2 => packed = (0..rng.below(200)).map(|_| rng.below(256) as u8).collect(),
                _ => {}
            }
            let dict = if round % 7 == 0 { &[][..] } else { &dict[..] };
            if let Some(out) = decode_alone(&packed, dict, raw) {
                assert_eq!(out.len(), raw);
            }
        }
    }

    #[test]
    fn references_before_the_dictionary_and_short_buffers_fail() {
        // Literal "ab", then a match at offset 3 with only 2 bytes behind it.
        let block = [0x20, b'a', b'b', 3, 0, 0x00];
        assert_eq!(decode_alone(&block, b"", 6), None);
        // With one dictionary byte the same offset is valid.
        assert_eq!(
            decode_alone(&block, b"x", 6).as_deref(),
            Some(&b"abxabx"[..])
        );
        let mut short = vec![0u8; 8];
        assert_eq!(decode(&[0x10, b'a'], &mut short, 0, 1), None);
    }

    #[test]
    fn a_new_dictionary_replaces_the_thread_buffer() {
        let doc = b"sozluk sozluk sozluk sozluk sozluk".repeat(8);
        let first = b"ilk sozluk".repeat(20);
        let second = b"ikinci baska".repeat(20);
        let mut out = Vec::new();
        for dict in [&first, &second, &first] {
            let packed = lz4_flex::block::compress_with_dict(&doc, dict);
            decode_with_dict(&packed, dict, 7, doc.len(), &mut out).unwrap();
            assert_eq!(out, doc);
        }
    }
}
