//! OFF1 typed offset payload used by FDBLOG04/TXN2 and FDBSEG04.
//! Safe borrowed UTF-8 views; typed metadata is validated without allocating.
mod dict_lz4;
mod prefix_lz4;

use crate::{DocView, Document, Key, Result, StoredDocument};
use serde_json::{Number, Value};
use std::collections::BTreeMap;

const HEADER: usize = 44;
const MAGIC: &[u8; 4] = b"OFF1";
/// A stored payload compressed with LZ4: `OFZ1`, u32 OFF1 length, LZ4 block.
const COMPRESSED: &[u8; 4] = b"OFZ1";
/// A stored payload compressed with LZ4 against its run's dictionary:
/// `OFZ2`, u32 OFF1 length, u32 CRC of the dictionary, LZ4 block. Only a
/// run source with that dictionary (FDBLOG05) holds it.
const DICTIONARY_COMPRESSED: &[u8; 4] = b"OFZ2";
/// Payloads in this range are stored compressed when that is smaller.
/// Larger documents stay OFF1 so reads can take only a window of the text.
pub(crate) const COMPRESS_MIN: usize = 128;
pub(crate) const COMPRESS_MAX: usize = 256 * 1024;

fn failure(message: impl std::fmt::Display) -> crate::Error {
    crate::Error::Corrupt(format!("binary payload: {message}"))
}

fn checked_utf8(bytes: &[u8]) -> Result<&str> {
    // Keep detailed std errors on invalid input; safe SIMD validation handles
    // long valid strings without copying or skipping any UTF-8 checks.
    if bytes.len() < 64 {
        return std::str::from_utf8(bytes).map_err(failure);
    }
    simdutf8::basic::from_utf8(bytes)
        .or_else(|_| std::str::from_utf8(bytes))
        .map_err(failure)
}

/// A run's payload dictionary: text the LZ4 window starts with, so each
/// payload is still compressed and read on its own. Source data: it is
/// stored in the run's `.fdb` and checked by CRC like the payloads.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Dict {
    bytes: Vec<u8>,
    crc: u32,
}

impl Dict {
    /// The LZ4 window: bytes further back are never referenced.
    pub(crate) const MAX: usize = 64 * 1024;
    pub(crate) fn new(bytes: Vec<u8>) -> Result<Self> {
        if bytes.is_empty() || bytes.len() > Self::MAX {
            return Err(crate::Error::Invalid("payload dictionary size".into()));
        }
        let crc = crate::format::crc(&bytes);
        Ok(Self { bytes, crc })
    }
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub(crate) fn crc(&self) -> u32 {
        self.crc
    }
}

/// Append the compressed form of the OFF1 bytes `raw` to `out` when it is
/// smaller (OFZ2 with `dict`, else OFZ1); `false` when nothing is appended.
fn compress_into(raw: &[u8], dict: Option<&Dict>, out: &mut Vec<u8>) -> bool {
    if !(COMPRESS_MIN..COMPRESS_MAX).contains(&raw.len()) {
        return false;
    }
    let Some(d) = dict else {
        let packed = lz4_flex::block::compress(raw);
        if packed.len() + 8 >= raw.len() {
            return false;
        }
        out.extend_from_slice(COMPRESSED);
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(&packed);
        return true;
    };
    let start = out.len();
    out.extend_from_slice(DICTIONARY_COMPRESSED);
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(&d.crc().to_le_bytes());
    // Kept only when the whole OFZ2 payload is smaller than OFF1.
    let limit = raw.len() - 12 - 1;
    let written = DICT_ENCODER.with(|cell| {
        let mut slot = cell.borrow_mut();
        let key = (d.bytes().as_ptr() as usize, d.crc(), d.bytes().len());
        if slot.as_ref().map(|(k, _)| *k) != Some(key) {
            *slot = Some((key, dict_lz4::DictEncoder::new(d.bytes())));
        }
        slot.as_mut().unwrap().1.compress(raw, limit, out)
    });
    if !written {
        out.truncate(start);
    }
    written
}

/// Process-wide counts of `recode` outcomes (`diag::payload_recodes`).
pub(crate) struct Recodes {
    pub(crate) copied: std::sync::atomic::AtomicU64,
    pub(crate) encoded: std::sync::atomic::AtomicU64,
    pub(crate) foreign: std::sync::atomic::AtomicU64,
}

pub(crate) static RECODES: Recodes = Recodes {
    copied: std::sync::atomic::AtomicU64::new(0),
    encoded: std::sync::atomic::AtomicU64::new(0),
    foreign: std::sync::atomic::AtomicU64::new(0),
};

/// A dictionary's identity: address, CRC and length.
type DictKey = (usize, u32, usize);

thread_local! {
    /// The last dictionary prepared for compression on this thread (a merge
    /// compresses with one dictionary).
    static DICT_ENCODER: std::cell::RefCell<Option<(DictKey, dict_lz4::DictEncoder)>> =
        const { std::cell::RefCell::new(None) };
}

/// Stored payload bytes (checked against their record) for a run whose
/// dictionary is `to`, read from a run whose dictionary is `from`. `None`
/// when the bytes are copied as they are: already compressed with `to`, or
/// smaller than compressing them again. OFZ2 of another dictionary is always
/// recoded, since the new run can not read it.
pub(crate) fn recode(
    stored: &[u8],
    from: Option<&Dict>,
    to: Option<&Dict>,
) -> Result<Option<Vec<u8>>> {
    use std::sync::atomic::Ordering::Relaxed;
    let foreign = match stored.get(..4) {
        Some(m) if m == DICTIONARY_COMPRESSED => {
            let crc = stored
                .get(8..12)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()));
            if to.is_some_and(|d| Some(d.crc()) == crc) {
                RECODES.copied.fetch_add(1, Relaxed);
                return Ok(None);
            }
            true
        }
        _ => false,
    };
    if to.is_none() && !foreign {
        RECODES.copied.fetch_add(1, Relaxed);
        return Ok(None);
    }
    if foreign {
        RECODES.foreign.fetch_add(1, Relaxed);
    } else {
        RECODES.encoded.fetch_add(1, Relaxed);
    }
    let raw = inflated_with(stored, from)?;
    let mut out = Vec::new();
    if compress_into(&raw, to, &mut out) || compress_into(&raw, None, &mut out) {
        if foreign || out.len() < stored.len() {
            return Ok(Some(out));
        }
        return Ok(None);
    }
    Ok(foreign.then(|| raw.into_owned()))
}

/// Encode `stored` as it is written to a source: OFF1, or OFZ1 when its
/// length is in `COMPRESS_MIN..COMPRESS_MAX` and compression makes it smaller.
pub(crate) fn store_into(stored: &StoredDocument, out: &mut Vec<u8>) -> Result<()> {
    store_view_into(stored.version, stored.document.view(), out)
}

pub(crate) fn store_view_into(version: u64, d: DocView<'_>, out: &mut Vec<u8>) -> Result<()> {
    let start = out.len();
    encode_view_into(version, d, out)?;
    // Only payloads in the compressed range are moved out (never a large one).
    if (COMPRESS_MIN..COMPRESS_MAX).contains(&(out.len() - start)) {
        let raw = out.split_off(start);
        store_encoded_into(&raw, out);
    }
    Ok(())
}

/// The stored form of an OFF1 payload.
pub(crate) fn store_encoded_into(raw: &[u8], out: &mut Vec<u8>) {
    if !compress_into(raw, None, out) {
        out.extend_from_slice(raw);
    }
}

/// Whether stored payload bytes are compressed.
pub(crate) fn is_compressed(bytes: &[u8]) -> bool {
    bytes.starts_with(COMPRESSED) || bytes.starts_with(DICTIONARY_COMPRESSED)
}

/// Write the OFF1 form of compressed stored payload bytes into `out`
/// (reused); `false` when the bytes are not compressed and `out` is unused.
/// Call after the transport CRC of the stored bytes has been checked.
/// OFZ2 needs `dict`, the dictionary of the run the bytes were read from.
pub(crate) fn inflate_into(bytes: &[u8], dict: Option<&Dict>, out: &mut Vec<u8>) -> Result<bool> {
    let Some((with_dict, raw)) = compressed_head(bytes)? else {
        return Ok(false);
    };
    let n = if with_dict {
        let dict = matching_dict(bytes, dict)?;
        prefix_lz4::decode_with_dict(&bytes[12..], dict.bytes(), dict.crc(), raw, out)
            .ok_or_else(|| failure("compressed block"))?;
        raw
    } else {
        out.clear();
        out.resize(raw, 0);
        lz4_flex::block::decompress_into(&bytes[8..], out).map_err(failure)?
    };
    if n != raw || !out.starts_with(MAGIC) {
        return Err(failure("compressed content"));
    }
    Ok(true)
}

/// `(dictionary?, OFF1 length)` of a compressed payload; `None` for OFF1.
fn compressed_head(bytes: &[u8]) -> Result<Option<(bool, usize)>> {
    let with_dict = bytes.starts_with(DICTIONARY_COMPRESSED);
    if !with_dict && !bytes.starts_with(COMPRESSED) {
        return Ok(None);
    }
    let head = if with_dict { 12 } else { 8 };
    if bytes.len() < head {
        return Err(failure("compressed header"));
    }
    let raw = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    if !(COMPRESS_MIN..COMPRESS_MAX).contains(&raw) || bytes.len() >= raw {
        return Err(failure("compressed length"));
    }
    Ok(Some((with_dict, raw)))
}

/// CRC of the dictionary a stored payload needs, if it needs one.
pub(crate) fn needed_dictionary(bytes: &[u8]) -> Option<u32> {
    let crc = bytes.get(8..12)?;
    (bytes.starts_with(DICTIONARY_COMPRESSED)).then(|| u32::from_le_bytes(crc.try_into().unwrap()))
}

/// `dict` when it is the dictionary an OFZ2 payload names.
fn matching_dict<'d>(bytes: &[u8], dict: Option<&'d Dict>) -> Result<&'d Dict> {
    let crc = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    dict.filter(|d| d.crc() == crc)
        .ok_or_else(|| failure("compressed with another dictionary"))
}

/// Reusable decoding buffer for hot read paths: lends the OFF1 form of a
/// stored payload without copying it out (a dictionary payload is decoded
/// right after the dictionary kept at the buffer's front).
#[derive(Default)]
pub(crate) struct Inflater(prefix_lz4::Prefixed);

impl Inflater {
    /// The OFF1 bytes of `bytes`: `bytes` itself when uncompressed, else
    /// decoded into this buffer. Call after the transport CRC was checked.
    pub(crate) fn body<'a>(&'a mut self, bytes: &'a [u8], dict: Option<&Dict>) -> Result<&'a [u8]> {
        let Some((with_dict, raw)) = compressed_head(bytes)? else {
            return Ok(bytes);
        };
        let body = if with_dict {
            let dict = matching_dict(bytes, dict)?;
            self.0
                .decode_with_dict(&bytes[12..], dict.bytes(), dict.crc(), raw)
                .ok_or_else(|| failure("compressed block"))?
        } else {
            let n = lz4_flex::block::decompress_into(&bytes[8..], self.0.plain_slot(raw))
                .map_err(failure)?;
            if n != raw {
                return Err(failure("compressed content"));
            }
            self.0.plain(raw)
        };
        if !body.starts_with(MAGIC) {
            return Err(failure("compressed content"));
        }
        Ok(body)
    }
}

/// The OFF1 form of stored payload bytes read from a run with `dict`.
pub(crate) fn inflated_with<'a>(
    bytes: &'a [u8],
    dict: Option<&Dict>,
) -> Result<std::borrow::Cow<'a, [u8]>> {
    let mut out = Vec::new();
    Ok(if inflate_into(bytes, dict, &mut out)? {
        std::borrow::Cow::Owned(out)
    } else {
        std::borrow::Cow::Borrowed(bytes)
    })
}

/// `take` of the OFF1 form of stored payload bytes, without a copy of them.
/// It must not inflate other bytes.
pub(crate) fn with_inflated<T>(
    bytes: &[u8],
    dict: Option<&Dict>,
    take: impl FnOnce(&[u8]) -> Result<T>,
) -> Result<T> {
    let Some((true, raw)) = compressed_head(bytes)? else {
        return take(&inflated_with(bytes, dict)?);
    };
    let dict = matching_dict(bytes, dict)?;
    let (input, prefix, crc) = (&bytes[12..], dict.bytes(), dict.crc());
    prefix_lz4::lend_with_dict(input, prefix, crc, raw, |out| {
        if !out.starts_with(MAGIC) {
            return Err(failure("compressed content"));
        }
        take(out)
    })
    .ok_or_else(|| failure("compressed block"))?
}

/// Legacy parsing is confined to replay/cache reads; new writes always use OFF1.
pub(crate) fn decode(bytes: &[u8]) -> Result<StoredDocument> {
    decode_with(bytes, None)
}

/// `decode` for payload bytes read from a run with `dict`.
pub(crate) fn decode_with(bytes: &[u8], dict: Option<&Dict>) -> Result<StoredDocument> {
    if is_compressed(bytes) {
        return decode(&inflated_with(bytes, dict)?);
    }
    if bytes.starts_with(MAGIC) {
        checked(bytes)?.to_document()
    } else {
        serde_json::from_slice(bytes).map_err(failure)
    }
}

fn size(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_| failure("binary length overflow"))
}
fn string(out: &mut Vec<u8>, s: &str) -> Result<()> {
    out.extend_from_slice(&size(s.len())?.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
    Ok(())
}
// Wire tags: null, false, true, signed, unsigned, float, string, list, map.
// Unsigned is an integer representation tag, preserving u64::MAX exactly.
fn value(out: &mut Vec<u8>, v: &Value, depth: usize) -> Result<()> {
    if depth > 128 {
        return Err(failure("binary depth"));
    }
    match v {
        Value::Null => out.push(0),
        Value::Bool(v) => out.push(if *v { 2 } else { 1 }),
        Value::Number(n) => {
            if n.is_f64() {
                out.push(5);
                out.extend_from_slice(&n.as_f64().unwrap().to_le_bytes());
            } else if let Some(n) = n.as_u64() {
                out.push(4);
                out.extend_from_slice(&n.to_le_bytes());
            } else {
                out.push(3);
                out.extend_from_slice(&n.as_i64().unwrap().to_le_bytes());
            }
        }
        Value::String(s) => {
            out.push(6);
            string(out, s)?;
        }
        Value::Array(a) => {
            out.push(7);
            out.extend_from_slice(&size(a.len())?.to_le_bytes());
            for v in a {
                value(out, v, depth + 1)?;
            }
        }
        Value::Object(m) => {
            out.push(8);
            out.extend_from_slice(&size(m.len())?.to_le_bytes());
            for (k, v) in m {
                string(out, k)?;
                value(out, v, depth + 1)?;
            }
        }
    }
    Ok(())
}

/// Encoded size without materializing JSON or allocating a payload.
pub(crate) fn encoded_len(d: &Document) -> Result<usize> {
    encoded_view_len(d.view())
}

pub(crate) fn encoded_view_len(d: DocView<'_>) -> Result<usize> {
    fn node(v: &Value, depth: usize) -> Result<usize> {
        if depth > 128 {
            return Err(crate::Error::Invalid(
                "binary metadata depth exceeds 128".into(),
            ));
        }
        Ok(match v {
            Value::Null | Value::Bool(_) => 1,
            Value::Number(_) => 9,
            Value::String(s) => 5 + s.len(),
            Value::Array(a) => {
                let mut n = 5;
                for v in a {
                    n += node(v, depth + 1)?;
                }
                n
            }
            Value::Object(m) => {
                let mut n = 5;
                for (k, v) in m {
                    n += 4 + k.len() + node(v, depth + 1)?;
                }
                n
            }
        })
    }
    let mut n = HEADER
        + d.key.scope.len()
        + d.key.collection.len()
        + d.key.id.len()
        + d.title.len()
        + d.text.len()
        + 8;
    for (k, v) in d.fields {
        n += 4 + k.len() + node(v, 0)?;
    }
    for k in d.links {
        n += 12 + k.scope.len() + k.collection.len() + k.id.len();
    }
    Ok(n)
}
pub fn encode(stored: &StoredDocument) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(encoded_len(&stored.document)?);
    encode_into(stored, &mut out)?;
    Ok(out)
}

pub(crate) fn encode_into(stored: &StoredDocument, out: &mut Vec<u8>) -> Result<()> {
    encode_view_into(stored.version, stored.document.view(), out)
}

pub(crate) fn encode_view_into(version: u64, d: DocView<'_>, out: &mut Vec<u8>) -> Result<()> {
    let (head, tail) = off1_parts(version, d)?;
    out.extend_from_slice(&head);
    out.extend_from_slice(d.title.as_bytes());
    out.extend_from_slice(d.text.as_bytes());
    out.extend_from_slice(&tail);
    Ok(())
}

/// The OFF1 payload of `d` without its title and text: the head (header and
/// key) and the tail (fields and links). The payload is head, title, text,
/// tail, so a large document is written from its own buffers, never copied.
pub(crate) fn off1_parts(version: u64, d: DocView<'_>) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut tail = Vec::new();
    tail.extend_from_slice(&size(d.fields.len())?.to_le_bytes());
    for (k, v) in d.fields {
        string(&mut tail, k)?;
        value(&mut tail, v, 0)?;
    }
    let links = tail.len();
    tail.extend_from_slice(&size(d.links.len())?.to_le_bytes());
    for k in d.links {
        string(&mut tail, &k.scope)?;
        string(&mut tail, &k.collection)?;
        string(&mut tail, &k.id)?;
    }
    let mut head =
        Vec::with_capacity(HEADER + d.key.scope.len() + d.key.collection.len() + d.key.id.len());
    head.extend_from_slice(MAGIC);
    head.extend_from_slice(&version.to_le_bytes());
    head.resize(HEADER, 0);
    let mut at = HEADER;
    let lens = [
        d.key.scope.len(),
        d.key.collection.len(),
        d.key.id.len(),
        d.title.len(),
        d.text.len(),
        links,
        tail.len() - links,
    ];
    for (i, len) in lens.into_iter().enumerate() {
        head[12 + i * 4..16 + i * 4].copy_from_slice(&size(at)?.to_le_bytes());
        at = at
            .checked_add(len)
            .ok_or_else(|| failure("binary length overflow"))?;
    }
    head[40..44].copy_from_slice(&size(at)?.to_le_bytes());
    for s in [&d.key.scope, &d.key.collection, &d.key.id] {
        head.extend_from_slice(s.as_bytes());
    }
    Ok((head, tail))
}
struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| failure("binary bounds"))?;
        let b = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| failure("binary bounds"))?;
        self.pos = end;
        Ok(b)
    }
    fn count(&mut self) -> Result<usize> {
        let n = u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize;
        // Each entry must consume at least one byte. Never reserve from untrusted counts.
        if n > self.bytes.len() - self.pos {
            return Err(failure("binary count"));
        }
        Ok(n)
    }
    fn string(&mut self) -> Result<&'a str> {
        let n = self.count()?;
        checked_utf8(self.take(n)?)
    }
    fn node(&mut self, depth: usize, decode: bool) -> Result<Option<Value>> {
        if depth > 128 {
            return Err(failure("binary depth"));
        }
        let tag = self.take(1)?[0];
        let result = match tag {
            0 => decode.then_some(Value::Null),
            1 | 2 => decode.then_some(Value::Bool(tag == 2)),
            3..=5 => {
                let b: [u8; 8] = self.take(8)?.try_into().unwrap();
                let n = match tag {
                    3 => Number::from(i64::from_le_bytes(b)),
                    4 => Number::from(u64::from_le_bytes(b)),
                    _ => Number::from_f64(f64::from_le_bytes(b))
                        .ok_or_else(|| failure("binary nonfinite"))?,
                };
                decode.then_some(Value::Number(n))
            }
            6 => {
                let s = self.string()?;
                decode.then(|| Value::String(s.to_owned()))
            }
            7 => {
                let count = self.count()?;
                let mut a = Vec::new();
                for _ in 0..count {
                    if let Some(v) = self.node(depth + 1, decode)? {
                        a.push(v);
                    }
                }
                decode.then_some(Value::Array(a))
            }
            8 => {
                let count = self.count()?;
                let mut m = serde_json::Map::new();
                let mut previous = None;
                for _ in 0..count {
                    let k = self.string()?;
                    if previous.is_some_and(|p| p >= k) {
                        return Err(failure("binary map order"));
                    }
                    previous = Some(k);
                    if let Some(v) = self.node(depth + 1, decode)? {
                        m.insert(k.to_owned(), v);
                    }
                }
                decode.then_some(Value::Object(m))
            }
            _ => return Err(failure("binary value tag")),
        };
        Ok(result)
    }
    fn end(&self) -> Result<()> {
        if self.pos != self.bytes.len() {
            return Err(failure("binary trailing bytes"));
        }
        Ok(())
    }
}
/// Piece size for reading large stored payloads.
pub(crate) const PIECE: usize = 64 * 1024;

/// Checks that bytes given in pieces form one UTF-8 string; a sequence may
/// span pieces.
#[derive(Default)]
struct Utf8Pieces {
    carry: [u8; 4],
    carried: usize,
    joined: Vec<u8>,
}
impl Utf8Pieces {
    fn feed(&mut self, mut bytes: &[u8]) -> Result<()> {
        if self.carried != 0 {
            // Complete the carried sequence with at most three more bytes.
            let take = bytes.len().min(4 - self.carried);
            self.joined.clear();
            self.joined.extend_from_slice(&self.carry[..self.carried]);
            self.joined.extend_from_slice(&bytes[..take]);
            match std::str::from_utf8(&self.joined) {
                Ok(_) => {
                    self.carried = 0;
                    bytes = &bytes[take..];
                }
                // The carried sequence completed; later bytes are checked below.
                Err(e) if e.valid_up_to() > 0 => {
                    let used = e.valid_up_to() - self.carried;
                    self.carried = 0;
                    bytes = &bytes[used..];
                }
                Err(e) if e.error_len().is_none() && take == bytes.len() => {
                    // Still incomplete: the piece ended inside the sequence.
                    self.carry[..self.joined.len()].copy_from_slice(&self.joined);
                    self.carried = self.joined.len();
                    return Ok(());
                }
                Err(e) => return Err(failure(e)),
            }
        }
        match simdutf8::compat::from_utf8(bytes) {
            Ok(_) => Ok(()),
            Err(e) if e.error_len().is_none() => {
                let rest = &bytes[e.valid_up_to()..];
                self.carry[..rest.len()].copy_from_slice(rest);
                self.carried = rest.len();
                Ok(())
            }
            Err(_) => Err(failure("invalid UTF-8 in a large string")),
        }
    }
    fn finish(&mut self) -> Result<()> {
        if self.carried != 0 {
            return Err(failure("truncated UTF-8 in a large string"));
        }
        Ok(())
    }
}

/// Read an OFF1 stored payload of `len` bytes from `read`, which fills its
/// buffer with the next bytes, in `PIECE` pieces. Every byte extends `state`
/// (a raw CRC state, as `crc_extend` takes it); title and text are checked as
/// UTF-8 and dropped. Returns an OFF1 payload with an empty title and text,
/// for `checked`, and their dropped length. Memory stays at about one piece
/// plus the key, fields and links.
pub(crate) fn read_without_text(
    len: usize,
    state: &mut u32,
    mut read: impl FnMut(&mut [u8]) -> Result<()>,
) -> Result<(Vec<u8>, usize)> {
    if len < HEADER {
        return Err(failure("binary header"));
    }
    let mut piece = vec![0; PIECE.min(len)];
    read(&mut piece[..HEADER])?;
    *state = crate::format::crc_extend(*state, &piece[..HEADER]);
    let header: [u8; HEADER] = piece[..HEADER].try_into().unwrap();
    if &header[..4] != MAGIC {
        return Err(failure("binary header"));
    }
    let mut offsets = [0usize; 8];
    for (i, offset) in offsets.iter_mut().enumerate() {
        *offset = u32::from_le_bytes(header[12 + i * 4..16 + i * 4].try_into().unwrap()) as usize;
    }
    if offsets[0] != HEADER || offsets[7] != len || !offsets.windows(2).all(|w| w[0] <= w[1]) {
        return Err(failure("binary offsets"));
    }
    let (title, text, kept_tail) = (offsets[3], offsets[4], offsets[5]);
    let dropped = kept_tail - title;
    let mut out = Vec::with_capacity(len - dropped);
    out.extend_from_slice(&header);
    let mut utf8 = Utf8Pieces::default();
    let mut at = HEADER;
    while at < len {
        crate::engine::maintenance::check()?;
        let n = (len - at).min(piece.len());
        read(&mut piece[..n])?;
        *state = crate::format::crc_extend(*state, &piece[..n]);
        let mut chunk = &piece[..n];
        let mut pos = at;
        while !chunk.is_empty() {
            // The next boundary: title start, text start, kept tail.
            let next = [title, text, kept_tail, len]
                .into_iter()
                .find(|b| *b > pos)
                .unwrap();
            let take = chunk.len().min(next - pos);
            let (part, rest) = chunk.split_at(take);
            if pos < title || pos >= kept_tail {
                out.extend_from_slice(part);
            } else {
                utf8.feed(part)?;
            }
            pos += take;
            if pos == text || pos == kept_tail {
                utf8.finish()?;
            }
            chunk = rest;
        }
        at += n;
    }
    utf8.finish()?;
    // Title and text become empty; later offsets move back by `dropped`.
    offsets[4] = title;
    for offset in &mut offsets[5..] {
        *offset -= dropped;
    }
    for (i, offset) in offsets.iter().enumerate() {
        out[12 + i * 4..16 + i * 4].copy_from_slice(&size(*offset)?.to_le_bytes());
    }
    Ok((out, dropped))
}

pub struct View<'a> {
    strings: [&'a str; 5],
    version: u64,
    fields: &'a [u8],
    links: &'a [u8],
}
fn fields(bytes: &[u8], decode: bool) -> Result<BTreeMap<String, Value>> {
    let mut c = Cursor { bytes, pos: 0 };
    let count = c.count()?;
    let mut result = BTreeMap::new();
    let mut previous = None;
    for _ in 0..count {
        let k = c.string()?;
        if previous.is_some_and(|p| p >= k) {
            return Err(failure("binary field order"));
        }
        previous = Some(k);
        if let Some(v) = c.node(0, decode)? {
            result.insert(k.to_owned(), v);
        }
    }
    c.end()?;
    Ok(result)
}
fn links(bytes: &[u8], decode: bool) -> Result<Vec<Key>> {
    let mut c = Cursor { bytes, pos: 0 };
    let count = c.count()?;
    let mut result = Vec::new();
    for _ in 0..count {
        let (scope, collection, id) = (c.string()?, c.string()?, c.string()?);
        if decode {
            result.push(Key::new(scope, collection, id));
        }
    }
    c.end()?;
    Ok(result)
}
/// Structural/UTF-8/metadata validation without document or field allocation.
/// Caller must also verify the transport CRC on every read.
pub fn checked(bytes: &[u8]) -> Result<View<'_>> {
    if bytes.len() < HEADER || &bytes[..4] != MAGIC {
        return Err(failure("binary header"));
    }
    let mut offsets = [0usize; 8];
    for (i, offset) in offsets.iter_mut().enumerate() {
        *offset = u32::from_le_bytes(bytes[12 + i * 4..16 + i * 4].try_into().unwrap()) as usize;
    }
    if offsets[0] != HEADER
        || offsets[7] != bytes.len()
        || !offsets.windows(2).all(|w| w[0] <= w[1])
    {
        return Err(failure("binary offsets"));
    }
    let mut strings = [""; 5];
    for i in 0..5 {
        strings[i] = checked_utf8(&bytes[offsets[i]..offsets[i + 1]])?;
    }
    let field_bytes = &bytes[offsets[5]..offsets[6]];
    let link_bytes = &bytes[offsets[6]..offsets[7]];
    fields(field_bytes, false)?;
    links(link_bytes, false)?;
    Ok(View {
        strings,
        version: u64::from_le_bytes(bytes[4..12].try_into().unwrap()),
        fields: field_bytes,
        links: link_bytes,
    })
}
impl View<'_> {
    /// The same document limits as validate_doc, without materializing strings
    /// or JSON values. checked() already guarantees canonical wire sizes.
    #[cold]
    #[inline(never)]
    pub(crate) fn validate_document(&self, encoded_len: usize) -> Result<()> {
        let (scope, collection, id) = self.key_parts();
        crate::validate_key_parts([scope, collection, id])?;
        let mut fields = Cursor {
            bytes: self.fields,
            pos: 0,
        };
        let field_count = fields.count()?;
        let mut links = Cursor {
            bytes: self.links,
            pos: 0,
        };
        let link_count = links.count()?;
        if self.title().len() + self.text().len() > crate::MAX_DOCUMENT_BYTES
            || field_count > 256
            || link_count > 1024
        {
            return Err(crate::Error::Invalid(
                "document exceeds text/field/link limits".into(),
            ));
        }
        for _ in 0..field_count {
            let name = fields.string()?;
            if name.is_empty() || name.len() > 256 {
                return Err(crate::Error::Invalid("invalid field name".into()));
            }
            fields.node(0, false)?;
        }
        fields.end()?;
        for _ in 0..link_count {
            let parts = [links.string()?, links.string()?, links.string()?];
            crate::validate_key_parts(parts)?;
            if parts[0] != scope {
                return Err(crate::Error::Invalid(
                    "links must stay within the same scope".into(),
                ));
            }
        }
        links.end()?;
        if encoded_len > crate::MAX_DOCUMENT_BYTES {
            return Err(crate::Error::Invalid(format!(
                "binary document is {encoded_len} bytes; the limit is {}",
                crate::MAX_DOCUMENT_BYTES
            )));
        }
        Ok(())
    }
    pub fn title(&self) -> &str {
        self.strings[3]
    }
    pub fn text(&self) -> &str {
        self.strings[4]
    }
    pub fn key_parts(&self) -> (&str, &str, &str) {
        (self.strings[0], self.strings[1], self.strings[2])
    }
    pub fn version(&self) -> u64 {
        self.version
    }
    /// The document's fields alone; title and text are not copied.
    pub(crate) fn fields(&self) -> Result<BTreeMap<String, Value>> {
        fields(self.fields, true)
    }
    pub fn to_document(&self) -> Result<StoredDocument> {
        let (scope, collection, id) = self.key_parts();
        Ok(StoredDocument {
            document: Document {
                key: { Key::new(scope, collection, id) },
                title: { self.title().to_owned() },
                text: { self.text().to_owned() },
                fields: { fields(self.fields, true)? },
                links: { links(self.links, true)? },
            },
            version: self.version,
        })
    }
}

#[cfg(test)]
mod document_limit_tests {
    use super::*;

    #[test]
    fn utf8_validation_matches_std_including_boundaries_and_invalid_bytes() {
        fn compare(bytes: &[u8]) {
            match (std::str::from_utf8(bytes), checked_utf8(bytes)) {
                (Ok(expected), Ok(actual)) => assert_eq!(actual, expected),
                (Err(expected), Err(actual)) => {
                    assert_eq!(actual.to_string(), failure(expected).to_string())
                }
                _ => panic!("UTF-8 validators disagree"),
            }
        }
        for text in ["plain ASCII", "İstanbul ışık", "東京", "🦀", "\0\u{10ffff}"] {
            for offset in 0..32 {
                let mut bytes = vec![b'a'; offset];
                bytes.extend(text.repeat(80).as_bytes());
                for cut in 0..bytes.len() - offset {
                    compare(&bytes[offset..offset + cut]);
                }
                for position in offset..bytes.len() {
                    let original = bytes[position];
                    for bad in [0x80, 0xc0, 0xed, 0xf5, 0xff] {
                        bytes[position] = bad;
                        compare(&bytes[offset..]);
                    }
                    bytes[position] = original;
                }
            }
        }
        let mut state = 0x12345678u32;
        for length in 0..300 {
            let bytes: Vec<_> = (0..length)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    state as u8
                })
                .collect();
            compare(&bytes);
        }
    }

    #[test]
    fn borrowed_limits_match_owned_validation() {
        let valid = Document {
            key: Key::new("şirket", "texts", "東京"),
            title: "🦀".into(),
            text: "body".into(),
            fields: BTreeMap::from([(
                "nested".into(),
                serde_json::json!({"a":[null,true,i64::MIN,u64::MAX,-0.0,"東京"]}),
            )]),
            links: vec![Key::new("şirket", "texts", "target")],
        };
        let mut cases = vec![valid.clone()];
        for component in 0..3 {
            for invalid in ["".to_owned(), "a\n".to_owned(), "x".repeat(1025)] {
                let mut doc = valid.clone();
                match component {
                    0 => doc.key.scope = invalid,
                    1 => doc.key.collection = invalid,
                    _ => doc.key.id = invalid,
                }
                cases.push(doc);
            }
        }
        // Around the old 2 MiB text limit and the 32 MiB document limit.
        let max = crate::MAX_DOCUMENT_BYTES;
        for length in [
            2 * 1024 * 1024 - valid.title.len(),
            2 * 1024 * 1024 + 1,
            max - 4096,
            max - valid.title.len(),
            max + 1,
        ] {
            let mut doc = valid.clone();
            doc.text = "x".repeat(length);
            cases.push(doc);
        }
        for name in ["".to_owned(), "x".repeat(256), "x".repeat(257)] {
            let mut doc = valid.clone();
            doc.fields = BTreeMap::from([(name, Value::Null)]);
            cases.push(doc);
        }
        for count in [256, 257] {
            let mut doc = valid.clone();
            doc.fields = (0..count)
                .map(|n| (format!("field{n}"), Value::Null))
                .collect();
            cases.push(doc);
        }
        for count in [1024, 1025] {
            let mut doc = valid.clone();
            doc.links = vec![Key::new("şirket", "texts", "target"); count];
            cases.push(doc);
        }
        for key in [
            Key::new("other", "texts", "target"),
            Key::new("şirket", "texts", "bad\0"),
        ] {
            let mut doc = valid.clone();
            doc.links = vec![key];
            cases.push(doc);
        }
        for size in [4 * 1024 * 1024, crate::MAX_DOCUMENT_BYTES] {
            let mut doc = valid.clone();
            doc.fields
                .insert("large".into(), Value::String("x".repeat(size)));
            cases.push(doc);
        }
        for document in cases {
            let expected = crate::validate_doc(&document).is_ok();
            let bytes = encode(&StoredDocument {
                document,
                version: 1,
            })
            .unwrap();
            let actual = checked(&bytes)
                .unwrap()
                .validate_document(bytes.len())
                .is_ok();
            assert_eq!(actual, expected);
        }
    }
}

#[cfg(test)]
mod piece_tests {
    use super::*;

    /// Feed `bytes` in pieces cut at `cuts`; same verdict as std.
    fn pieces_ok(bytes: &[u8], cuts: &[usize]) -> bool {
        let mut utf8 = Utf8Pieces::default();
        let mut at = 0;
        for &cut in cuts.iter().chain([bytes.len()].iter()) {
            let cut = cut.clamp(at, bytes.len());
            if utf8.feed(&bytes[at..cut]).is_err() {
                return false;
            }
            at = cut;
        }
        utf8.finish().is_ok()
    }

    #[test]
    fn utf8_pieces_match_std_for_every_cut() {
        let mut samples: Vec<Vec<u8>> = ["", "a", "ışık", "東京", "🦀x🦀", "aİ東🦀"]
            .iter()
            .map(|s| s.as_bytes().to_vec())
            .collect();
        let base = "aİ東🦀".as_bytes().to_vec();
        for at in 0..base.len() {
            for bad in [0x80, 0xc0, 0xed, 0xf5, 0xff] {
                let mut b = base.clone();
                b[at] = bad;
                samples.push(b);
            }
            samples.push(base[..at].to_vec());
            samples.push(base[at..].to_vec());
        }
        for bytes in samples {
            let expected = std::str::from_utf8(&bytes).is_ok();
            for a in 0..=bytes.len() {
                for b in a..=bytes.len() {
                    assert_eq!(pieces_ok(&bytes, &[a, b]), expected, "{bytes:?} {a} {b}");
                }
            }
        }
    }

    fn stored(title: String, text: String) -> StoredDocument {
        StoredDocument {
            version: 9,
            document: Document {
                key: Key::new("şirket", "東京", "büyük"),
                title,
                text,
                fields: BTreeMap::from([
                    ("mtime".into(), serde_json::json!(1234567)),
                    ("tag".into(), serde_json::json!(["ışık", {"n": 1.5}])),
                ]),
                links: vec![Key::new("şirket", "東京", "hedef")],
            },
        }
    }

    fn run(bytes: &[u8]) -> Result<(Vec<u8>, usize, u32)> {
        let (mut state, mut at) = (!0, 0);
        let (meta, dropped) = read_without_text(bytes.len(), &mut state, |piece| {
            piece.copy_from_slice(&bytes[at..at + piece.len()]);
            at += piece.len();
            Ok(())
        })?;
        assert_eq!(at, bytes.len());
        Ok((meta, dropped, !state))
    }

    #[test]
    fn read_without_text_matches_the_whole_payload() {
        // Multi-byte characters land on every position around piece edges.
        for shift in 0..5 {
            let title = format!("{}🦀 başlık", "t".repeat(shift));
            let text = format!(
                "{}{}",
                "x".repeat(PIECE - 70 + shift),
                "ışık東京🦀".repeat(PIECE / 3)
            );
            let s = stored(title.clone(), text.clone());
            let bytes = encode(&s).unwrap();
            let (meta, dropped, crc) = run(&bytes).unwrap();
            assert_eq!(crc, crate::format::crc(&bytes));
            assert_eq!(dropped, title.len() + text.len());
            let view = checked(&meta).unwrap();
            let full = checked(&bytes).unwrap();
            assert_eq!(view.key_parts(), full.key_parts());
            assert_eq!(view.version(), full.version());
            assert_eq!(view.fields().unwrap(), s.document.fields);
            let doc = view.to_document().unwrap();
            assert_eq!(doc.document.links, s.document.links);
            assert!(doc.document.title.is_empty() && doc.document.text.is_empty());
        }
    }

    #[test]
    fn read_without_text_refuses_bad_utf8_and_offsets() {
        let text = format!("{}ışık", "y".repeat(2 * PIECE));
        let bytes = encode(&stored("başlık".into(), text)).unwrap();
        // A character split between title and text is two invalid strings.
        let mut cut = encode(&stored("aı".into(), "b".repeat(PIECE * 2))).unwrap();
        let title_end = u32::from_le_bytes(cut[28..32].try_into().unwrap()) as usize;
        let text_start = title_end;
        cut[16 + 12..16 + 16].copy_from_slice(&((text_start - 1) as u32).to_le_bytes());
        assert!(run(&cut).is_err(), "split character");
        // A bad byte in the text, the title, or an offset is refused; other
        // bytes may parse but change the CRC.
        let text_at = u32::from_le_bytes(bytes[28..32].try_into().unwrap()) as usize;
        for at in [
            0,
            5,
            13,
            30,
            44,
            60,
            text_at + 3,
            text_at + PIECE,
            bytes.len() - 2,
        ] {
            let mut b = bytes.clone();
            b[at] = 0xff;
            match run(&b) {
                Err(_) => {}
                Ok((_, _, crc)) => assert_ne!(crc, crate::format::crc(&bytes), "byte {at}"),
            }
        }
        for at in [text_at + 1, text_at + PIECE + 1] {
            let mut b = bytes.clone();
            b[at] = 0xc3;
            b[at + 1] = b'a';
            assert!(run(&b).is_err(), "bad UTF-8 at {at}");
        }
        assert!(run(&bytes[..43]).is_err());
    }
}
