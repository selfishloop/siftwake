//! The compact form of a document below `COMPRESS_MAX`: tag, version, title
//! length, key, fields, links, title, and the text as the rest. Lengths and
//! counts are varints and integers take only their significant bytes, so a
//! short document does not carry the 44-byte OFF1 header.
//!
//! The text has no length of its own: the length (and CRC) of the stored
//! payload, or the decoded length of a compressed one, ends it.
use super::{Cursor, View, checked_utf8, failure, fields, links, size};
use crate::{DocView, Result};
use serde_json::Value;

/// First byte of the form; no other stored payload starts with it.
pub(super) const TAG: u8 = 1;

pub(super) fn varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

/// The varint at the front of `bytes` and its length; `None` when it is cut,
/// too long or not in its shortest form.
pub(super) fn read_varint(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut n = 0u64;
    for (at, &byte) in bytes.iter().take(10).enumerate() {
        let part = u64::from(byte & 127);
        if at == 9 && byte > 1 {
            return None;
        }
        n |= part << (7 * at);
        if byte < 128 {
            return (at == 0 || byte != 0).then_some((n, at + 1));
        }
    }
    None
}

fn string(out: &mut Vec<u8>, s: &str) {
    varint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

/// Integer tags: `UNSIGNED + n` or `NEGATIVE + n`, then the `n` significant
/// low bytes of the value or of its complement. The other tags are OFF1's.
pub(super) const UNSIGNED: u8 = 16;
pub(super) const NEGATIVE: u8 = 32;

fn integer(out: &mut Vec<u8>, tag: u8, n: u64) {
    let len = 8 - n.leading_zeros() as usize / 8;
    out.push(tag + len as u8);
    out.extend_from_slice(&n.to_le_bytes()[..len]);
}

fn value(out: &mut Vec<u8>, v: &Value, depth: usize) -> Result<()> {
    if depth > 128 {
        return Err(failure("binary depth"));
    }
    match v {
        Value::Null => out.push(0),
        Value::Bool(v) => out.push(if *v { 2 } else { 1 }),
        Value::Number(n) => {
            if let Some(n) = n.as_u64() {
                integer(out, UNSIGNED, n);
            } else if let Some(n) = n.as_i64() {
                integer(out, NEGATIVE, !(n as u64));
            } else {
                out.push(5);
                out.extend_from_slice(&n.as_f64().unwrap().to_le_bytes());
            }
        }
        Value::String(s) => {
            out.push(6);
            string(out, s);
        }
        Value::Array(a) => {
            out.push(7);
            varint(out, a.len() as u64);
            for v in a {
                value(out, v, depth + 1)?;
            }
        }
        Value::Object(m) => {
            out.push(8);
            varint(out, m.len() as u64);
            for (k, v) in m {
                string(out, k);
                value(out, v, depth + 1)?;
            }
        }
    }
    Ok(())
}

pub(super) fn encode_into(version: u64, d: DocView<'_>, out: &mut Vec<u8>) -> Result<()> {
    size(d.title.len() + d.text.len())?;
    out.push(TAG);
    varint(out, version);
    varint(out, d.title.len() as u64);
    string(out, &d.key.id);
    string(out, &d.key.scope);
    string(out, &d.key.collection);
    varint(out, d.fields.len() as u64);
    for (k, v) in d.fields {
        string(out, k);
        value(out, v, 0)?;
    }
    varint(out, d.links.len() as u64);
    for k in d.links {
        string(out, &k.scope);
        string(out, &k.collection);
        string(out, &k.id);
    }
    out.extend_from_slice(d.title.as_bytes());
    out.extend_from_slice(d.text.as_bytes());
    Ok(())
}

/// `checked` for this form.
pub(super) fn checked(bytes: &[u8]) -> Result<View<'_>> {
    let mut c = Cursor {
        bytes,
        pos: 1,
        compact: true,
    };
    let version = c.varint()?;
    let title = c.count()?;
    let id = c.string()?;
    let scope = c.string()?;
    let collection = c.string()?;
    let fields_at = c.pos;
    fields(&mut c, false)?;
    let links_at = c.pos;
    links(&mut c, false)?;
    let links_end = c.pos;
    let title = checked_utf8(c.take(title)?)?;
    let text = checked_utf8(&bytes[c.pos..])?;
    Ok(View {
        strings: [scope, collection, id, title, text],
        version,
        fields: &bytes[fields_at..links_at],
        links: &bytes[links_at..links_end],
        compact: true,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{checked, encode, encoded_len};
    use super::*;
    use crate::{Document, Key, StoredDocument};

    fn stored(fields: serde_json::Value) -> StoredDocument {
        StoredDocument {
            version: 300,
            document: Document {
                key: Key::new("şirket", "東京", "büyük"),
                title: "🦀 başlık".into(),
                text: "ışıklı metin".into(),
                fields: serde_json::from_value(fields).unwrap(),
                links: vec![Key::new("şirket", "東京", "hedef")],
            },
        }
    }

    #[test]
    fn varints_round_trip_in_one_form_only() {
        for shift in 0..64 {
            for n in [(1u64 << shift) - 1, 1 << shift, (1 << shift) | 1, u64::MAX] {
                let mut out = vec![];
                varint(&mut out, n);
                assert_eq!(read_varint(&out), Some((n, out.len())));
                for cut in 0..out.len() {
                    assert_eq!(read_varint(&out[..cut]), None);
                }
            }
        }
        assert_eq!(read_varint(&[0x80, 0]), None, "longer than needed");
        assert_eq!(read_varint(&[0xff; 10]), None, "above u64");
        assert_eq!(read_varint(&[0x80; 11]), None);
    }

    #[test]
    fn every_value_reads_back_and_is_never_longer_than_off1() {
        let numbers: Vec<serde_json::Value> = (0..64)
            .flat_map(|shift| {
                let n = 1u64 << shift;
                [
                    n.into(),
                    (n - 1).into(),
                    (n as i64).wrapping_neg().into(),
                    (n as i64 - (shift < 63) as i64).into(),
                ]
            })
            .collect();
        for fields in [
            serde_json::json!({}),
            serde_json::json!({"n": numbers}),
            serde_json::json!({"max": u64::MAX, "min": i64::MIN, "zero": 0, "minus": -1}),
            serde_json::json!({"f": [0.0, -0.0, 1.5, f64::MAX, f64::MIN_POSITIVE]}),
            serde_json::json!({"o": {"a": null, "b": [true, false, "ışık", {}, []]}, "s": ""}),
        ] {
            let stored = stored(fields);
            let bytes = encode(&stored).unwrap();
            assert_eq!(bytes[0], TAG);
            assert!(bytes.len() <= encoded_len(&stored.document).unwrap());
            let view = checked(&bytes).unwrap();
            assert_eq!(view.to_document().unwrap(), stored);
            assert_eq!(view.fields().unwrap(), stored.document.fields);
            view.validate_document(bytes.len()).unwrap();
        }
    }

    #[test]
    fn cuts_and_changed_bytes_never_panic() {
        let whole = stored(serde_json::json!({"a": [1, -2, 3.5, "x"], "b": {"c": null}}));
        let bytes = encode(&whole).unwrap();
        let text = bytes.len() - whole.document.text.len();
        for cut in 0..text {
            assert!(checked(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        for at in 0..bytes.len() {
            for bit in 0..8 {
                let mut bad = bytes.clone();
                bad[at] ^= 1 << bit;
                if let Ok(view) = checked(&bad) {
                    let _ = view.to_document().unwrap();
                    let _ = view.validate_document(bad.len());
                }
            }
        }
        // Integers have one form: no leading zero byte, at most eight.
        for bad in [
            &[UNSIGNED + 1, 0][..],
            &[NEGATIVE + 2, 7, 0],
            &[UNSIGNED + 9, 1, 1, 1, 1, 1, 1, 1, 1, 1],
            // A complement above i64's range.
            &[NEGATIVE + 8, 1, 1, 1, 1, 1, 1, 1, 0x80],
            // OFF1's fixed integers.
            &[4, 1, 0, 0, 0, 0, 0, 0, 0],
        ] {
            let mut c = Cursor {
                bytes: bad,
                pos: 0,
                compact: true,
            };
            assert!(c.node(0, true).is_err(), "{bad:?}");
        }
    }
}
