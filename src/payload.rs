//! Stored documents. Below `COMPRESS_MAX` they are written in the compact form
//! (`compact`), compressed when that is smaller: with LZ4 by a commit, with the
//! run's dictionary by maintenance, short ones then with Zstandard. Larger ones
//! are OFF1, a fixed header of offsets, never compressed. Safe borrowed UTF-8 views; typed
//! metadata is validated without allocating.
//!
//! Releases up to 0.4.0 wrote small documents as OFF1, OFZ1 and OFZ2; those are
//! still read, and a merge rewrites them.
mod compact;
mod dict_lz4;
mod dict_zstd;
mod prefix_lz4;

use crate::{DocView, Document, Key, Result, StoredDocument};
use serde_json::{Number, Value};
use std::collections::BTreeMap;

const HEADER: usize = 44;
const MAGIC: &[u8; 4] = b"OFF1";
/// The compact form compressed with LZ4: tag, varint length of the compact
/// form, LZ4 block.
const LZ4: u8 = 2;
/// The compact form compressed with Zstandard and its run's dictionary: tag,
/// low 16 bits of the dictionary's CRC, varint length of the compact form, one
/// frame. Only a run source with that dictionary (FDBLOG07) holds it.
const ZSTD: u8 = 3;
/// As `ZSTD`, with an LZ4 block.
const DICTIONARY_LZ4: u8 = 4;
/// Releases 0.3.0 to 0.4.0: OFF1 compressed with LZ4: `OFZ1`, u32 OFF1 length,
/// LZ4 block.
const COMPRESSED: &[u8; 4] = b"OFZ1";
/// Releases 0.3.2 to 0.4.0: OFF1 compressed with LZ4 against its run's
/// dictionary: `OFZ2`, u32 OFF1 length, u32 CRC of the dictionary, LZ4 block.
/// Only a run source with that dictionary (FDBLOG05) holds it.
const DICTIONARY_COMPRESSED: &[u8; 4] = b"OFZ2";
/// Longest compact form maintenance compresses with Zstandard. It takes 20-27%
/// less than LZ4 with the same dictionary, but decodes at less than half the
/// speed: 0.1 us more for 300 bytes, 1.8 us for 1,000 bytes of random words; with no limit,
/// substring searches over long ones took a quarter longer (50k articles).
const ZSTD_MAX: usize = 2048;
/// Shorter payloads are not worth an LZ4 block; one with a dictionary is.
const LZ4_MIN: usize = 128;
/// Documents whose OFF1 form is at least this long are stored as OFF1, so
/// reads can take them in pieces; shorter ones in the compact form.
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

/// A run's payload dictionary: text its documents are compressed against, so
/// each is still stored and read on its own. Source data: it is stored in the
/// run's `.swdb` and checked by CRC like the payloads.
pub(crate) struct Dict {
    bytes: Vec<u8>,
    crc: u32,
    /// Written by a release before 0.4.1: its payloads are read with it, new
    /// ones are not compressed with it.
    pub(crate) outdated: bool,
    /// Prepared for decoding at the first read.
    prepared: std::sync::OnceLock<Option<zstd_safe::DDict<'static>>>,
}

impl std::fmt::Debug for Dict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Dict({} bytes, crc {:08x})", self.bytes.len(), self.crc)
    }
}
impl PartialEq for Dict {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.bytes.as_ptr(), other.bytes.as_ptr())
            || (self.crc == other.crc
                && self.outdated == other.outdated
                && self.bytes == other.bytes)
    }
}

impl Dict {
    /// Also the window of an OFZ2 block.
    pub(crate) const MAX: usize = 64 * 1024;
    pub(crate) fn new(bytes: Vec<u8>) -> Result<Self> {
        if bytes.is_empty() || bytes.len() > Self::MAX {
            return Err(crate::Error::Invalid("payload dictionary size".into()));
        }
        let crc = crate::format::crc(&bytes);
        Ok(Self {
            bytes,
            crc,
            outdated: false,
            prepared: std::sync::OnceLock::new(),
        })
    }
    /// The process's one copy of this dictionary: the runs of a database share
    /// one, and it is held once however many are open.
    pub(crate) fn shared(self) -> std::sync::Arc<Self> {
        use std::sync::{Arc, Mutex, PoisonError, Weak};
        static OPEN: Mutex<Vec<Weak<Dict>>> = Mutex::new(Vec::new());
        let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
        open.retain(|d| d.strong_count() > 0);
        let same = open.iter().filter_map(Weak::upgrade).find(|d| **d == self);
        same.unwrap_or_else(|| {
            let dict = Arc::new(self);
            open.push(Arc::downgrade(&dict));
            dict
        })
    }
    /// A dictionary trained on `samples` (compact forms of `lengths` bytes,
    /// one after the other). Samples too few or too alike to train on are the
    /// dictionary themselves.
    pub(crate) fn trained(samples: &[u8], lengths: &[usize]) -> Result<Self> {
        let mut bytes = Vec::with_capacity(Self::MAX);
        match zstd_safe::train_from_buffer(&mut bytes, samples, lengths) {
            Ok(n) if n >= Self::MAX / 8 => {}
            _ => bytes = samples[..samples.len().min(Self::MAX)].to_vec(),
        }
        Self::new(bytes)
    }
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub(crate) fn crc(&self) -> u32 {
        self.crc
    }
    fn tag(&self) -> [u8; 2] {
        (self.crc as u16).to_le_bytes()
    }
    fn key(&self) -> DictKey {
        (self.bytes.as_ptr() as usize, self.crc, self.bytes.len())
    }
    fn prepared(&self) -> Option<&zstd_safe::DDict<'static>> {
        self.prepared
            .get_or_init(|| zstd_safe::DDict::try_create(&self.bytes))
            .as_ref()
    }
}

/// Append the compressed form of the compact payload `raw` to `out` when it is
/// smaller (Zstandard with `dict`, else LZ4); `false` when nothing is appended.
fn compress_into(raw: &[u8], dict: Option<&Dict>, out: &mut Vec<u8>) -> bool {
    if raw.first() != Some(&compact::TAG) {
        return false;
    }
    let start = out.len();
    let Some(dict) = dict else {
        if raw.len() < LZ4_MIN {
            return false;
        }
        let packed = lz4_flex::block::compress(raw);
        out.push(LZ4);
        compact::varint(out, raw.len() as u64);
        if out.len() - start + packed.len() >= raw.len() {
            out.truncate(start);
            return false;
        }
        out.extend_from_slice(&packed);
        return true;
    };
    let short = raw.len() <= ZSTD_MAX;
    out.push(if short { ZSTD } else { DICTIONARY_LZ4 });
    out.extend_from_slice(&dict.tag());
    compact::varint(out, raw.len() as u64);
    // Kept only when the whole payload is smaller than the compact form.
    let limit = raw.len().saturating_sub(out.len() - start + 1);
    let written = match limit {
        0 => false,
        _ if short => dict_zstd::compress(raw, dict, limit, out),
        _ => LZ4_ENCODER.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.as_ref().is_none_or(|(key, _)| *key != dict.key()) {
                *slot = Some((dict.key(), dict_lz4::DictEncoder::new(dict.bytes())));
            }
            slot.as_mut().unwrap().1.compress(raw, limit, out)
        }),
    };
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

thread_local! {
    /// The dictionary prepared for LZ4 on this thread.
    static LZ4_ENCODER: std::cell::RefCell<Option<(DictKey, dict_lz4::DictEncoder)>> =
        const { std::cell::RefCell::new(None) };
}

/// Frees this thread's encoders, once a merge is done with its dictionary.
pub(crate) fn release_encoders() {
    LZ4_ENCODER.with(|cell| *cell.borrow_mut() = None);
    dict_zstd::release_encoder();
}

/// A dictionary's identity: address, CRC and length.
type DictKey = (usize, u32, usize);

/// Stored payload bytes (checked against their record) for a run whose
/// dictionary is `to`, read from a run whose dictionary is `from`. `None`
/// when the bytes are copied as they are: already compressed with `to`, or
/// smaller than compressing them again. A payload of another dictionary is
/// always recoded, since the new run can not read it, and so is a small one of
/// a release before 0.4.1.
pub(crate) fn recode(
    stored: &[u8],
    from: Option<&Dict>,
    to: Option<&Dict>,
) -> Result<Option<Vec<u8>>> {
    use std::sync::atomic::Ordering::Relaxed;
    let head = head(stored)?;
    let old = matches!(head.form, Form::Off1 | Form::Ofz1 | Form::Ofz2);
    let foreign = match head.form {
        // The dictionary itself, not only the bits the payload names.
        Form::Zstd | Form::DictionaryLz4 => from != to,
        Form::Ofz2 => true,
        _ => false,
    };
    let current = matches!(head.form, Form::Zstd | Form::DictionaryLz4);
    if !old && !foreign && (to.is_none() || current) {
        RECODES.copied.fetch_add(1, Relaxed);
        return Ok(None);
    }
    if foreign {
        RECODES.foreign.fetch_add(1, Relaxed);
    } else {
        RECODES.encoded.fetch_add(1, Relaxed);
    }
    let mut raw = inflated_with(stored, from)?;
    if old {
        let mut compact = Vec::new();
        encode_into(&decode(&raw)?, &mut compact)?;
        // OFF1 stays OFF1 at `COMPRESS_MAX`.
        raw = compact.into();
    }
    let mut out = Vec::new();
    if !compress_into(&raw, to, &mut out) && !(to.is_some() && compress_into(&raw, None, &mut out))
    {
        out = raw.into_owned();
    }
    Ok((old || foreign || out.len() < stored.len()).then_some(out))
}

/// Encode `stored` as a commit writes it: OFF1 from `COMPRESS_MAX` on, else the
/// compact form, compressed with LZ4 when that is smaller.
pub(crate) fn store_into(stored: &StoredDocument, out: &mut Vec<u8>) -> Result<()> {
    store_view_into(stored.version, stored.document.view(), out)
}

pub(crate) fn store_view_into(version: u64, d: DocView<'_>, out: &mut Vec<u8>) -> Result<()> {
    let start = out.len();
    encode_view_into(version, d, out)?;
    // A large payload is never moved out.
    if out.get(start) == Some(&compact::TAG) {
        let raw = out.split_off(start);
        store_encoded_into(&raw, out);
    }
    Ok(())
}

/// The stored form of an encoded payload.
pub(crate) fn store_encoded_into(raw: &[u8], out: &mut Vec<u8>) {
    if !compress_into(raw, None, out) {
        out.extend_from_slice(raw);
    }
}

/// How stored payload bytes are held.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    /// Encoded, not compressed; `checked` reads both.
    Compact,
    Off1,
    Lz4,
    Zstd,
    DictionaryLz4,
    Ofz1,
    Ofz2,
}

/// The front of stored payload bytes: the form, the length of the encoded
/// payload, and where the compressed block starts.
struct Head {
    form: Form,
    raw: usize,
    block: usize,
}

fn head(bytes: &[u8]) -> Result<Head> {
    let new = |form, at: usize| {
        let (raw, n) = (bytes.get(at..))
            .and_then(compact::read_varint)
            .ok_or_else(|| failure("compressed header"))?;
        Ok::<_, crate::Error>((form, raw as usize, at + n))
    };
    let old = |form, block: usize| {
        if bytes.len() < block {
            return Err(failure("compressed header"));
        }
        let raw = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        Ok((form, raw as usize, block))
    };
    let (form, raw, block) = match bytes.first() {
        Some(&LZ4) => new(Form::Lz4, 1)?,
        Some(&ZSTD) => new(Form::Zstd, 3)?,
        Some(&DICTIONARY_LZ4) => new(Form::DictionaryLz4, 3)?,
        _ if bytes.starts_with(COMPRESSED) => old(Form::Ofz1, 8)?,
        _ if bytes.starts_with(DICTIONARY_COMPRESSED) => old(Form::Ofz2, 12)?,
        first => {
            return Ok(Head {
                form: if first == Some(&compact::TAG) {
                    Form::Compact
                } else {
                    Form::Off1
                },
                raw: bytes.len(),
                block: 0,
            });
        }
    };
    if raw >= COMPRESS_MAX || bytes.len() >= raw {
        return Err(failure("compressed length"));
    }
    Ok(Head { form, raw, block })
}

/// Whether stored payload bytes are compressed.
pub(crate) fn is_compressed(bytes: &[u8]) -> bool {
    matches!(bytes.first(), Some(&LZ4 | &ZSTD | &DICTIONARY_LZ4))
        || bytes.starts_with(COMPRESSED)
        || bytes.starts_with(DICTIONARY_COMPRESSED)
}

/// Write the encoded form of compressed stored payload bytes into `out`
/// (reused); `false` when the bytes are not compressed and `out` is unused.
/// Call after the transport CRC of the stored bytes has been checked.
/// `dict` is the dictionary of the run the bytes were read from.
pub(crate) fn inflate_into(bytes: &[u8], dict: Option<&Dict>, out: &mut Vec<u8>) -> Result<bool> {
    let head = head(bytes)?;
    if matches!(head.form, Form::Compact | Form::Off1) {
        return Ok(false);
    }
    if matches!(head.form, Form::DictionaryLz4 | Form::Ofz2) {
        with_inflated(bytes, dict, |body| {
            out.clear();
            out.extend_from_slice(body);
            Ok(())
        })?;
        return Ok(true);
    }
    out.clear();
    out.resize(head.raw, 0);
    decode_block(bytes, &head, dict, out)?;
    Ok(true)
}

/// Decodes a block that is not LZ4 with a dictionary into `out` (`head.raw` bytes).
fn decode_block(bytes: &[u8], head: &Head, dict: Option<&Dict>, out: &mut [u8]) -> Result<()> {
    let block = &bytes[head.block..];
    if head.form == Form::Zstd {
        let dict = matching_dict(bytes, dict)?;
        dict_zstd::decompress(block, dict, out).ok_or_else(|| failure("compressed block"))?;
    } else if lz4_flex::block::decompress_into(block, out).map_err(failure)? != head.raw {
        return Err(failure("compressed content"));
    }
    encoded_as(head.form, out)
}

/// Checks that decoded bytes are what their form holds.
fn encoded_as(form: Form, body: &[u8]) -> Result<()> {
    let sound = match form {
        Form::Lz4 | Form::Zstd | Form::DictionaryLz4 => body.first() == Some(&compact::TAG),
        _ => body.starts_with(MAGIC),
    };
    sound
        .then_some(())
        .ok_or_else(|| failure("compressed content"))
}

/// Whether stored payload bytes need a dictionary, and whether `dict` is the
/// one they name.
pub(crate) fn names_dictionary(bytes: &[u8], dict: Option<&Dict>) -> Option<bool> {
    let named = if bytes.starts_with(DICTIONARY_COMPRESSED) {
        dict.map(|d| bytes.get(8..12) == Some(&d.crc().to_le_bytes()))
    } else if matches!(bytes.first(), Some(&ZSTD | &DICTIONARY_LZ4)) {
        dict.map(|d| bytes.get(1..3) == Some(&d.tag()))
    } else {
        return None;
    };
    Some(named == Some(true))
}

/// `dict` when it is the dictionary a payload names.
fn matching_dict<'d>(bytes: &[u8], dict: Option<&'d Dict>) -> Result<&'d Dict> {
    dict.filter(|_| names_dictionary(bytes, dict) == Some(true))
        .ok_or_else(|| failure("compressed with another dictionary"))
}

/// Reusable decoding buffer for hot read paths: lends the encoded form of a
/// stored payload without copying it out (an LZ4 block with a dictionary is
/// decoded right after the dictionary kept at the buffer's front).
#[derive(Default)]
pub(crate) struct Inflater(prefix_lz4::Prefixed);

impl Inflater {
    /// The encoded form of `bytes`: `bytes` itself when uncompressed, else
    /// decoded into this buffer. Call after the transport CRC was checked.
    pub(crate) fn body<'a>(&'a mut self, bytes: &'a [u8], dict: Option<&Dict>) -> Result<&'a [u8]> {
        let head = head(bytes)?;
        match head.form {
            Form::Compact | Form::Off1 => Ok(bytes),
            Form::DictionaryLz4 | Form::Ofz2 => {
                let dict = matching_dict(bytes, dict)?;
                let body = (self.0)
                    .decode_with_dict(&bytes[head.block..], dict.bytes(), dict.crc(), head.raw)
                    .ok_or_else(|| failure("compressed block"))?;
                encoded_as(head.form, body)?;
                Ok(body)
            }
            _ => {
                decode_block(bytes, &head, dict, self.0.plain_slot(head.raw))?;
                Ok(self.0.plain(head.raw))
            }
        }
    }
}

/// The encoded form of stored payload bytes read from a run with `dict`.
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

/// `take` of the encoded form of stored payload bytes, without a copy of them.
/// It must not inflate other bytes.
pub(crate) fn with_inflated<T>(
    bytes: &[u8],
    dict: Option<&Dict>,
    take: impl FnOnce(&[u8]) -> Result<T>,
) -> Result<T> {
    if !is_compressed(bytes) {
        return take(bytes);
    }
    INFLATER.with(|cell| take(cell.borrow_mut().body(bytes, dict)?))
}

thread_local! {
    static INFLATER: std::cell::RefCell<Inflater> =
        const { std::cell::RefCell::new(Inflater(prefix_lz4::Prefixed::new())) };
}

/// Legacy (JSON) parsing is confined to replay/cache reads.
pub(crate) fn decode(bytes: &[u8]) -> Result<StoredDocument> {
    decode_with(bytes, None)
}

/// `decode` for payload bytes read from a run with `dict`.
pub(crate) fn decode_with(bytes: &[u8], dict: Option<&Dict>) -> Result<StoredDocument> {
    if is_compressed(bytes) {
        return decode(&inflated_with(bytes, dict)?);
    }
    if bytes.starts_with(MAGIC) || bytes.first() == Some(&compact::TAG) {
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

/// OFF1 size without materializing JSON or allocating a payload: the exact
/// size from `COMPRESS_MAX` on, an upper bound of the stored one below.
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
    if encoded_view_len(d)? < COMPRESS_MAX {
        return compact::encode_into(version, d, out);
    }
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
    /// Lengths, counts and integers are those of the compact form.
    compact: bool,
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
    fn varint(&mut self) -> Result<u64> {
        let (n, len) = compact::read_varint(&self.bytes[self.pos..])
            .ok_or_else(|| failure("binary varint"))?;
        self.pos += len;
        Ok(n)
    }
    fn count(&mut self) -> Result<usize> {
        let n = if self.compact {
            usize::try_from(self.varint()?).map_err(failure)?
        } else {
            u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize
        };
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
            compact::UNSIGNED..=40 if self.compact => {
                let len = usize::from(tag % 16);
                let b = self.take(len)?;
                let mut n = [0; 8];
                let sound = len <= 8 && b.last() != Some(&0) && matches!(tag, 16..=24 | 32..=40);
                if !sound {
                    return Err(failure("binary integer"));
                }
                n[..len].copy_from_slice(b);
                let n = u64::from_le_bytes(n);
                let n = if tag < compact::NEGATIVE {
                    Number::from(n)
                } else {
                    let n = i64::try_from(n).map_err(failure)?;
                    Number::from(!n)
                };
                decode.then_some(Value::Number(n))
            }
            3 | 4 if self.compact => return Err(failure("binary value tag")),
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
    compact: bool,
}
fn fields(c: &mut Cursor<'_>, decode: bool) -> Result<BTreeMap<String, Value>> {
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
    Ok(result)
}
fn links(c: &mut Cursor<'_>, decode: bool) -> Result<Vec<Key>> {
    let count = c.count()?;
    let mut result = Vec::new();
    for _ in 0..count {
        let (scope, collection, id) = (c.string()?, c.string()?, c.string()?);
        if decode {
            result.push(Key::new(scope, collection, id));
        }
    }
    Ok(result)
}
/// Structural/UTF-8/metadata validation without document or field allocation.
/// Caller must also verify the transport CRC on every read.
pub fn checked(bytes: &[u8]) -> Result<View<'_>> {
    if bytes.first() == Some(&compact::TAG) {
        return compact::checked(bytes);
    }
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
    let view = View {
        strings,
        version: u64::from_le_bytes(bytes[4..12].try_into().unwrap()),
        fields: &bytes[offsets[5]..offsets[6]],
        links: &bytes[offsets[6]..offsets[7]],
        compact: false,
    };
    let mut c = view.cursor(view.fields);
    fields(&mut c, false)?;
    c.end()?;
    let mut c = view.cursor(view.links);
    links(&mut c, false)?;
    c.end()?;
    Ok(view)
}
impl View<'_> {
    fn cursor<'b>(&self, bytes: &'b [u8]) -> Cursor<'b> {
        Cursor {
            bytes,
            pos: 0,
            compact: self.compact,
        }
    }
    /// The same document limits as validate_doc, without materializing strings
    /// or JSON values. checked() already guarantees canonical wire sizes.
    #[cold]
    #[inline(never)]
    pub(crate) fn validate_document(&self, encoded_len: usize) -> Result<()> {
        let (scope, collection, id) = self.key_parts();
        crate::validate_key_parts([scope, collection, id])?;
        let mut fields = self.cursor(self.fields);
        let field_count = fields.count()?;
        let mut links = self.cursor(self.links);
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
        fields(&mut self.cursor(self.fields), true)
    }
    /// The integer in the field `name`, as `Value::as_i64` gives it.
    pub(crate) fn integer_field(&self, name: &str) -> Result<Option<i64>> {
        let mut c = self.cursor(self.fields);
        for _ in 0..c.count()? {
            // `checked` found the names in order.
            match c.string()?.cmp(name) {
                std::cmp::Ordering::Less => c.node(0, false)?,
                std::cmp::Ordering::Equal => {
                    return Ok(c.node(0, true)?.and_then(|v| v.as_i64()));
                }
                std::cmp::Ordering::Greater => break,
            };
        }
        Ok(None)
    }
    pub fn to_document(&self) -> Result<StoredDocument> {
        let (scope, collection, id) = self.key_parts();
        Ok(StoredDocument {
            document: Document {
                key: { Key::new(scope, collection, id) },
                title: { self.title().to_owned() },
                text: { self.text().to_owned() },
                fields: self.fields()?,
                links: links(&mut self.cursor(self.links), true)?,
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
    fn an_integer_field_is_that_of_the_decoded_fields() {
        let fields = serde_json::json!({
            "a": 0, "b": -1, "c": i64::MAX, "d": i64::MIN, "e": u64::MAX, "f": 1.0,
            "g": "7", "h": null, "i": [7], "j": {"a": 7}, "k": true, "ş": 7,
        });
        for text in ["short".to_owned(), "x".repeat(COMPRESS_MAX)] {
            let stored = StoredDocument {
                version: 1,
                document: Document {
                    key: Key::new("shared", "texts", "one"),
                    title: String::new(),
                    text,
                    fields: serde_json::from_value(fields.clone()).unwrap(),
                    links: vec![],
                },
            };
            let bytes = encode(&stored).unwrap();
            let view = checked(&bytes).unwrap();
            for name in [
                "", "a", "aa", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "ş", "z",
            ] {
                let expected = stored.document.fields.get(name).and_then(Value::as_i64);
                assert_eq!(view.integer_field(name).unwrap(), expected, "{name:?}");
            }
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
        let text = format!("{}ışık", "y".repeat(5 * PIECE));
        let bytes = encode(&stored("başlık".into(), text)).unwrap();
        // A character split between title and text is two invalid strings.
        let mut cut = encode(&stored("aı".into(), "b".repeat(PIECE * 5))).unwrap();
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
