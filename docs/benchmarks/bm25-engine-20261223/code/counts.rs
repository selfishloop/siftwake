//! Trial: how often a word is in a document, as four bits.
const VALUES: [f32; 8] = [1.0, 2.0, 3.0, 4.5, 7.0, 11.5, 20.0, 40.0];
pub(crate) const AVERAGE: f32 = 400.0;
pub(crate) const BLOCK: usize = 128;
pub(crate) const ENTRY: usize = 13;
pub(crate) fn code(count: u32) -> u8 {
    let c = match count & 0x7fff_ffff {
        0 | 1 => 0,
        2 => 1,
        3 => 2,
        4 | 5 => 3,
        6..=8 => 4,
        9..=14 => 5,
        15..=25 => 6,
        _ => 7,
    };
    c | if count >> 31 == 1 { 8 } else { 0 }
}
pub(crate) fn join(a: u8, b: u8) -> u8 {
    let sum = VALUES[a as usize & 7] + VALUES[b as usize & 7];
    code(sum as u32) | (a | b) & 8
}
pub(crate) fn length_code(l: u32) -> u8 {
    if l < 8 {
        l as u8
    } else {
        let s = 31 - l.leading_zeros() - 3;
        ((s + 1) << 3) as u8 | ((l >> s) & 7) as u8
    }
}
fn length(b: u8) -> u32 {
    let (e, m) = (u32::from(b >> 3), u32::from(b & 7));
    if e == 0 { m } else { (8 | m) << (e - 1) }
}
/// A document's length code and, in the high byte, its title's words.
pub(crate) fn document_code(words: u32, title: u32) -> u16 {
    u16::from(length_code(words)) | (title.min(255) as u16) << 8
}
/// Scores are stored as bytes; this is the largest.
pub(crate) const MOST: f32 = 2.26;
pub(crate) const SCALE: f32 = 255.0 / MOST;
/// What a word in the title adds: more in a short title.
fn title_table() -> &'static [f32; 256] {
    static T: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let weight = std::env::var("TITLE").map_or(2.0, |v| v.parse().unwrap());
        std::array::from_fn(|n| weight / (1.0 + 1.2 * (0.25 + 0.75 * n as f32 / 3.0)))
    })
}
#[derive(Clone, Copy)]
pub(crate) struct Scores(&'static [[f32; 16]; 256], &'static [f32; 256]);
impl Scores {
    pub(crate) fn new() -> Self {
        Self(table(), title_table())
    }
    #[inline(always)]
    pub(crate) fn of(self, document: u16, q: u8) -> f32 {
        let s = self.0[document as usize & 255][q as usize & 15];
        if q > 7 { s + self.1[document as usize >> 8] } else { s }
    }
}
fn table() -> &'static [[f32; 16]; 256] {
    static T: std::sync::OnceLock<Box<[[f32; 16]; 256]>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut t = Box::new([[0.0; 16]; 256]);
        for (b, row) in t.iter_mut().enumerate() {
            let norm = 1.2 * (0.25 + 0.75 * length((b as u8).min(231)) as f32 / AVERAGE);
            for (q, v) in row.iter_mut().enumerate() {
                let n = VALUES[q & 7];
                *v = n / (n + norm);
            }
        }
        t
    })
}
fn varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 128 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}
fn size(v: u32) -> u32 {
    (32 - (v | 1).leading_zeros()).div_ceil(7)
}
/// Buffers kept from word to word.
#[derive(Default)]
pub(crate) struct Writer {
    body: Vec<u8>,
    entries: Vec<u8>,
}
/// One word's record: its length, then per 128 documents one bit "not exactly
/// once" and a nibble for those; more than 128 have a table of the blocks
/// (last slot, start in the slot list, start here, best score) in front.
/// Returns the word's best score.
impl Writer {
    pub(crate) fn put(&mut self, out: &mut Vec<u8>, slots: &[u32], codes: &[u8], lengths: &[u16]) -> u8 {
        let t = Scores::new();
        let score = |slot: u32, q: u8| t.of(lengths[slot as usize], q);
        // Most words are in one document.
        if let (&[slot], &[q]) = (slots, codes) {
            if q == 0 {
                out.push(0);
            } else {
                out.extend_from_slice(&[2, 1, q]);
            }
            return (score(slot, q) * SCALE).ceil() as u8;
        }
        let long = slots.len() > BLOCK;
        let body = &mut self.body;
        body.clear();
        self.entries.clear();
        let (mut gap, mut previous, mut best) = (size(slots.len() as u32), 0, 0f32);
        let mut any = 0;
        for (s, q) in slots.chunks(BLOCK).zip(codes.chunks(BLOCK)) {
            let (g, at) = (gap, body.len());
            let mut max = 0f32;
            body.resize(at + s.len().div_ceil(8), 0);
            let mut high = false;
            for (i, (&slot, &q)) in s.iter().zip(q).enumerate() {
                if long {
                    gap += size(slot - previous);
                    previous = slot;
                }
                max = max.max(score(slot, q));
                any |= q;
                if q != 0 {
                    body[at + i / 8] |= 1 << (i % 8);
                    if high {
                        *body.last_mut().unwrap() |= q << 4;
                    } else {
                        body.push(q);
                    }
                    high = !high;
                }
            }
            best = best.max(max);
            if long {
                for v in [previous, g, at as u32] {
                    self.entries.extend_from_slice(&v.to_le_bytes());
                }
                self.entries.push((max * SCALE).ceil() as u8);
            }
        }
        if !long && any == 0 {
            out.push(0);
        } else {
            varint(out, (self.entries.len() + body.len()) as u32);
            out.extend_from_slice(&self.entries);
            out.extend_from_slice(body);
        }
        (best * SCALE).ceil() as u8
    }
}
