//! LZ4 block compression against a run dictionary whose hash table is built
//! once. `lz4_flex` rebuilds its table from the whole dictionary for every
//! document (about 21k hashes for 64 KiB); here each document starts from a
//! copy of the prepared table. The output is a standard LZ4 block that
//! `lz4_flex` and `prefix_lz4` decode with the same dictionary.
//!
//! Self-contained (no crate imports) so the benchmark probe can include it.

/// Hash table size: `1 << BITS` entries of u32 positions.
pub const BITS: u32 = 15;
/// Shortest match written (4..=8): positions are hashed over this many
/// bytes. Fewer, longer matches decode faster.
pub const MIN_ACCEPT: usize = 6;
const EMPTY: u32 = u32::MAX;
const MIN_MATCH: usize = 4;
/// The last match starts at least this far before the end (LZ4 format).
const MF_LIMIT: usize = 12;
/// The block ends with at least this many literals (LZ4 format).
const LAST_LITERALS: usize = 5;
const MAX_OFFSET: usize = 65_535;

#[inline(always)]
fn read64(buf: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(buf[at..at + 8].try_into().unwrap())
}

/// Hash of the first `mask` bytes at a position (`mask` keeps them).
#[inline(always)]
fn hash(key: u64, shift: u32) -> usize {
    (key.wrapping_mul(0x9E37_79B1_85EB_CA87) >> shift) as usize
}

/// A dictionary prepared for compression: its bytes at the front of a work
/// buffer and the hash table of every position in it.
pub struct DictEncoder {
    /// Dictionary bytes, then the document being compressed.
    buffer: Vec<u8>,
    dict_len: usize,
    prepared: Box<[u32]>,
    table: Box<[u32]>,
    shift: u32,
    /// Bytes hashed and required for a match.
    min_len: usize,
}

impl DictEncoder {
    pub fn new(dict: &[u8]) -> Self {
        Self::with(dict, BITS, MIN_ACCEPT)
    }

    /// `bits` of hash table, matches of at least `min_len` bytes.
    pub fn with(dict: &[u8], bits: u32, min_len: usize) -> Self {
        let shift = 64 - bits;
        let min_len = min_len.clamp(MIN_MATCH, 8);
        let mask = key_mask(min_len);
        let mut prepared = vec![EMPTY; 1 << bits].into_boxed_slice();
        // Later (closer) positions win: smaller offsets, longer reach.
        let mut i = 0;
        while i + 8 <= dict.len() {
            prepared[hash(read64(dict, i) & mask, shift)] = i as u32;
            i += 1;
        }
        Self {
            buffer: dict.to_vec(),
            dict_len: dict.len(),
            table: prepared.clone(),
            prepared,
            shift,
            min_len,
        }
    }

    /// Appends the LZ4 block of `input` to `out` when it is at most `limit`
    /// bytes; `false` (and `out` unchanged) when it would be larger.
    pub fn compress(&mut self, input: &[u8], limit: usize, out: &mut Vec<u8>) -> bool {
        let start_len = out.len();
        self.buffer.truncate(self.dict_len);
        self.buffer.extend_from_slice(input);
        self.table.copy_from_slice(&self.prepared);
        let written = compress_block(
            &self.buffer,
            self.dict_len,
            &mut self.table,
            (self.shift, self.min_len),
            limit,
            out,
        );
        if !written {
            out.truncate(start_len);
        }
        // Large documents should not pin their size.
        if self.buffer.capacity() > self.dict_len + 1024 * 1024 {
            self.buffer.truncate(self.dict_len);
            self.buffer.shrink_to(self.dict_len + 64 * 1024);
        }
        written
    }
}

fn key_mask(bytes: usize) -> u64 {
    if bytes >= 8 {
        u64::MAX
    } else {
        (1u64 << (bytes * 8)) - 1
    }
}

fn push_length(out: &mut Vec<u8>, mut n: usize) {
    while n >= 255 {
        out.push(255);
        n -= 255;
    }
    out.push(n as u8);
}

fn push_sequence(out: &mut Vec<u8>, literals: &[u8], offset: usize, match_len: usize) {
    let lit = literals.len();
    let code = match_len - MIN_MATCH;
    out.push(((lit.min(15) as u8) << 4) | code.min(15) as u8);
    if lit >= 15 {
        push_length(out, lit - 15);
    }
    out.extend_from_slice(literals);
    out.extend_from_slice(&(offset as u16).to_le_bytes());
    if code >= 15 {
        push_length(out, code - 15);
    }
}

fn push_last_literals(out: &mut Vec<u8>, literals: &[u8]) {
    let lit = literals.len();
    out.push((lit.min(15) as u8) << 4);
    if lit >= 15 {
        push_length(out, lit - 15);
    }
    out.extend_from_slice(literals);
}

/// Greedy LZ4 over `buf[base..]`, with `buf[..base]` as the dictionary
/// already in `table`. Stops with `false` once `out` grows past `limit`.
fn compress_block(
    buf: &[u8],
    base: usize,
    table: &mut [u32],
    (shift, min_len): (u32, usize),
    limit: usize,
    out: &mut Vec<u8>,
) -> bool {
    let end = buf.len();
    // Worst case of an incompressible block, capped by the caller's limit.
    out.reserve((end - base + (end - base) / 255 + 16).min(limit));
    let limit = out.len() + limit;
    let mut anchor = base;
    let mask = key_mask(min_len);
    if end - base > MF_LIMIT {
        let match_limit = end - MF_LIMIT;
        let match_end_limit = end - LAST_LITERALS;
        let mut ip = base;
        let mut misses = 0usize;
        while ip < match_limit {
            // `ip + 8 <= end` here: `match_limit` is 12 bytes before it.
            let key = read64(buf, ip) & mask;
            let h = hash(key, shift);
            let candidate = table[h];
            table[h] = ip as u32;
            let found = candidate != EMPTY
                && ip - candidate as usize <= MAX_OFFSET
                && read64(buf, candidate as usize) & mask == key;
            if !found {
                // Skip faster through incompressible stretches (as LZ4 does).
                misses += 1;
                ip += 1 + (misses >> 6);
                continue;
            }
            misses = 0;
            let (mut from, mut at) = (candidate as usize, ip);
            while at > anchor && from > 0 && buf[at - 1] == buf[from - 1] {
                at -= 1;
                from -= 1;
            }
            let mut len = min_len + (ip - at);
            // Extend 8 bytes at a time, then the rest byte by byte.
            while at + len + 8 <= match_end_limit {
                let a = u64::from_le_bytes(buf[from + len..from + len + 8].try_into().unwrap());
                let b = u64::from_le_bytes(buf[at + len..at + len + 8].try_into().unwrap());
                let diff = a ^ b;
                if diff != 0 {
                    len += (diff.trailing_zeros() / 8) as usize;
                    break;
                }
                len += 8;
            }
            if at + len + 8 > match_end_limit {
                while at + len < match_end_limit && buf[from + len] == buf[at + len] {
                    len += 1;
                }
            }
            push_sequence(out, &buf[anchor..at], at - from, len);
            if out.len() > limit {
                return false;
            }
            ip = at + len;
            anchor = ip;
            // Positions inside the match feed later matches.
            if ip - 2 < match_limit {
                table[hash(read64(buf, ip - 2) & mask, shift)] = (ip - 2) as u32;
            }
        }
    }
    push_last_literals(out, &buf[anchor..end]);
    out.len() <= limit
}

#[cfg(test)]
mod tests {
    use super::*;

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
                    let b = rng.below(256) as u8;
                    out.extend(std::iter::repeat_n(b, 1 + rng.below(300)));
                }
                _ => out.extend_from_slice(WORDS[rng.below(WORDS.len())].as_bytes()),
            }
        }
        out.truncate(len);
        out
    }

    #[test]
    fn lz4_flex_decodes_the_input_back() {
        let mut rng = Rng(0x1234_5678_9abc_def1);
        for round in 0..400 {
            let dict = {
                let n = 4 + rng.below(64 * 1024 - 4);
                text(&mut rng, n)
            };
            let mut encoder = DictEncoder::with(&dict, 10 + (round % 6) as u32, 4 + round % 9);
            for doc_round in 0..8 {
                let len = match doc_round % 4 {
                    0 => rng.below(20),
                    1 => 128 + rng.below(2000),
                    _ => rng.below(80_000),
                };
                let mut doc = text(&mut rng, len);
                if doc.len() > 64 && rng.below(2) == 0 {
                    let at = rng.below(dict.len());
                    let n = (dict.len() - at).min(rng.below(doc.len()));
                    let to = rng.below(doc.len() - n + 1);
                    doc[to..to + n].copy_from_slice(&dict[at..at + n]);
                }
                let mut out = vec![7u8; 3];
                assert!(encoder.compress(&doc, usize::MAX / 2, &mut out));
                assert_eq!(&out[..3], &[7, 7, 7]);
                let block = &out[3..];
                let mut back = vec![0u8; doc.len()];
                let n = lz4_flex::block::decompress_into_with_dict(block, &mut back, &dict)
                    .unwrap_or_else(|e| panic!("round {round}/{doc_round}: {e}"));
                assert_eq!(n, doc.len());
                assert_eq!(back, doc, "round {round}/{doc_round}");
            }
        }
    }

    #[test]
    fn a_limit_stops_without_touching_the_output() {
        let mut rng = Rng(77);
        let dict = text(&mut rng, 4000);
        let noise: Vec<u8> = (0..5000).map(|_| rng.below(256) as u8).collect();
        let mut encoder = DictEncoder::new(&dict);
        let mut out = b"head".to_vec();
        assert!(!encoder.compress(&noise, noise.len() - 1, &mut out));
        assert_eq!(out, b"head");
        // The same encoder still compresses the next document correctly.
        let doc = [&dict[100..1100], &dict[2000..3000]].concat();
        assert!(encoder.compress(&doc, doc.len(), &mut out));
        assert!(out.len() - 4 < doc.len() / 4, "dictionary matches are used");
        let mut back = vec![0u8; doc.len()];
        lz4_flex::block::decompress_into_with_dict(&out[4..], &mut back, &dict).unwrap();
        assert_eq!(back, doc);
    }
}
