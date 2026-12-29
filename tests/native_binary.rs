//! Native persistent binary format; no optional payload feature or overlay.
use serde_json::json;
#[allow(unused_imports)]
use siftwake::diag::*;
use siftwake::{Database, Document, Error, Guard, Key, Mutation, Query};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
/// Header and footer magic of a native index written today: SEG07.
#[allow(dead_code)]
const NATIVE: (&[u8; 8], &[u8; 8]) = (b"FDBSEG07", b"FDBEND07");
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "fdb-native-binary-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn document(id: &str) -> Document {
    Document {
        key: Key::new("shared", "texts", id),
        title: "İSTANBUL 東京 🦀".into(),
        text: "Şirket\n bilançosu \"ham\" \\ metin".into(),
        fields: BTreeMap::from([(
            "nested".into(),
            json!({"null":null,"bool":true,"signed":i64::MIN,"unsigned":u64::MAX,"float":-0.0,"list":[false,"東京",{"x":[1,2]}]}),
        )]),
        links: vec![Key::new("shared", "texts", "target")],
    }
}
fn put(d: Document) -> Mutation {
    Mutation::Put {
        document: d,
        guard: Guard::Any,
    }
}
fn immutable_source(path: &std::path::Path) -> PathBuf {
    fs::read_dir(path)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "swdb") && p.with_extension("idx").exists())
        .unwrap()
}

#[test]
fn native_binary_roundtrip_versions_queries_and_cache_rebuild() {
    let temp = Temp::new();
    let expected = document("a");
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(vec![put(expected.clone())]).unwrap();
    let before = db.get(&expected.key).unwrap().unwrap();
    db.compact().unwrap();
    let mut q = Query::new("shared");
    q.text = "istanbul bilançosu".into();
    assert_eq!(
        db.search(&exact_count(&q)).unwrap().hits,
        vec![before.clone()]
    );
    drop(db);
    let source = immutable_source(&temp.0);
    let raw = fs::read(&source).unwrap();
    assert_eq!(&raw[..8], b"FDBLOG06");
    assert_eq!(&raw[8..12], b"TXN2");
    // Small documents no longer carry the fixed OFF1 header.
    assert!(!raw.windows(4).any(|w| w == b"OFF1"));
    let idx = source.with_extension("idx");
    assert_eq!(&fs::read(&idx).unwrap()[..8], NATIVE.0);
    assert!(!fs::read_dir(&temp.0).unwrap().any(|e| {
        e.unwrap()
            .path()
            .extension()
            .is_some_and(|s| s == "payload-bench")
    }));
    fs::remove_file(idx).unwrap();
    let mut db = Database::open(&temp.0).unwrap();
    assert_eq!(
        serde_json::to_vec(&db.get(&expected.key).unwrap().unwrap()).unwrap(),
        serde_json::to_vec(&before).unwrap()
    );
    assert_eq!(db.search(&exact_count(&q)).unwrap().hits, vec![before]);
    let mut changed = expected.clone();
    changed.text = "yeni altın".into();
    db.commit(vec![put(changed.clone())]).unwrap();
    assert_eq!(db.search(&exact_count(&q)).unwrap().total.count(), 0);
    db.compact().unwrap();
    drop(db);
    let mut db = Database::open(&temp.0).unwrap();
    assert_eq!(db.get(&expected.key).unwrap().unwrap().document, changed);
    db.commit(vec![Mutation::Delete {
        key: expected.key.clone(),
        guard: Guard::Any,
    }])
    .unwrap();
    db.compact().unwrap();
    drop(db);
    assert!(
        Database::open(&temp.0)
            .unwrap()
            .get(&expected.key)
            .unwrap()
            .is_none()
    );
}

#[test]
fn crc_valid_index_sequence_cannot_replace_the_published_source_sequence() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(vec![put(document("a"))]).unwrap();
    db.compact().unwrap();
    drop(db);
    let source = immutable_source(&temp.0);
    let original = fs::read(&source).unwrap();
    let path = source.with_extension("idx");
    let mut bytes = fs::read(&path).unwrap();
    let sequence = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    bytes[8..16].copy_from_slice(&(sequence + 1).to_le_bytes());
    let footer = bytes.len() - 32;
    let checksum = crc32fast::hash(&bytes[..footer]);
    bytes[footer + 24..footer + 28].copy_from_slice(&checksum.to_le_bytes());
    let checksum = crc32fast::hash(&bytes[footer..footer + 28]);
    bytes[footer + 28..].copy_from_slice(&checksum.to_le_bytes());
    fs::write(path, bytes).unwrap();
    assert!(
        matches!(Database::open(&temp.0), Err(Error::Corrupt(message)) if message == "source/index sequence mismatch")
    );
    assert_eq!(fs::read(source).unwrap(), original);
}

#[test]
fn intact_binary_cache_never_hides_cut_or_corrupt_published_source() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(vec![put(document("a"))]).unwrap();
    db.compact().unwrap();
    drop(db);
    let path = immutable_source(&temp.0);
    let bytes = fs::read(&path).unwrap();
    let cache = fs::read(path.with_extension("idx")).unwrap();
    for cut in [0, 7, 8, 31, bytes.len() - 1] {
        fs::write(&path, &bytes[..cut]).unwrap();
        assert!(matches!(Database::open(&temp.0), Err(Error::Corrupt(_))));
        assert_eq!(fs::read(path.with_extension("idx")).unwrap(), cache);
    }
    for position in [0, 8, 28, 40, bytes.len() - 1] {
        let mut changed = bytes.clone();
        changed[position] ^= 1;
        fs::write(&path, changed).unwrap();
        assert!(matches!(Database::open(&temp.0), Err(Error::Corrupt(_))));
    }
    // A valid frame CRC must not bypass the independently published source CRC.
    // Change text, then repair both payload and header checksums, keeping .idx intact.
    let ieee_crc = |bytes: &[u8]| {
        let mut state = !0u32;
        for byte in bytes {
            state ^= *byte as u32;
            for _ in 0..8 {
                state = (state >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(state & 1));
            }
        }
        !state
    };
    let mut changed = bytes.clone();
    let position = changed
        .windows(5)
        .position(|part| part == b"bilan")
        .unwrap();
    let payload_len = u32::from_le_bytes(changed[12..16].try_into().unwrap()) as usize;
    assert!((32..32 + payload_len).contains(&position));
    changed[position] ^= 0x20;
    let payload_crc = ieee_crc(&changed[32..32 + payload_len]);
    changed[24..28].copy_from_slice(&payload_crc.to_le_bytes());
    let header_crc = ieee_crc(&changed[8..28]);
    changed[28..32].copy_from_slice(&header_crc.to_le_bytes());
    assert_ne!(ieee_crc(&changed), ieee_crc(&bytes));
    fs::write(&path, changed).unwrap();
    assert!(
        matches!(Database::open(&temp.0), Err(Error::Corrupt(message)) if message == "source checkpoint checksum mismatch")
    );
    assert_eq!(fs::read(path.with_extension("idx")).unwrap(), cache);
    // A provisional rebuild must not publish a cache for a bad authoritative source.
    fs::remove_file(path.with_extension("idx")).unwrap();
    assert!(
        matches!(Database::open(&temp.0), Err(Error::Corrupt(message)) if message == "source checkpoint checksum mismatch")
    );
    assert!(!path.with_extension("idx").exists());
    fs::write(&path, bytes).unwrap();
    assert_eq!(
        Database::open(&temp.0).unwrap().stats().unwrap().documents,
        1
    );
}

#[test]
fn explicit_log_check_rejects_partial_tail_without_repairing_it() {
    use std::io::Write;
    let temp = Temp::new();
    let db = Database::open(&temp.0).unwrap();
    db.check_integrity().unwrap();
    let active = fs::read_dir(&temp.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "swdb"))
        .unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(&active)
        .unwrap()
        .write_all(b"TXN2")
        .unwrap();
    let bytes = fs::read(&active).unwrap();
    assert!(matches!(db.check_integrity(), Err(Error::Corrupt(_))));
    assert_eq!(fs::read(active).unwrap(), bytes);
}

#[test]
fn block_cache_is_optional_and_does_not_hide_bad_sources_or_change_seg04() {
    let temp = Temp::new();
    let expected = document("a");
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(vec![put(expected.clone())]).unwrap();
    db.compact().unwrap();
    let source = immutable_source(&temp.0);
    let idx = source.with_extension("idx");
    let before_source = fs::read(&source).unwrap();
    let before_index = fs::read(&idx).unwrap();
    db.prepare_open_checks().unwrap();
    drop(db);
    let cache = fs::read(source.with_extension("vfy")).unwrap();
    assert_eq!(&cache[..8], b"FDBVFY01");
    assert_eq!(fs::read(&source).unwrap(), before_source);
    assert_eq!(fs::read(&idx).unwrap(), before_index);
    for bytes in [&cache[..7], &cache[..cache.len() - 1], cache.as_slice()] {
        fs::write(source.with_extension("vfy"), bytes).unwrap();
        let db = Database::open(&temp.0).unwrap();
        assert_eq!(db.get(&expected.key).unwrap().unwrap().document, expected);
    }
    let mut corrupt = before_source.clone();
    let n = corrupt.windows(5).position(|w| w == b"bilan").unwrap();
    corrupt[n] ^= 1;
    fs::write(&source, &corrupt).unwrap();
    let db = Database::open(&temp.0).unwrap();
    assert!(matches!(db.get(&expected.key), Err(Error::Damaged(_))));
    drop(db);
    fs::write(&source, &before_source).unwrap();
    // Full/old readers ignore VFY01 and still accept the unmodified SEG04.
    let db = Database::open(&temp.0).unwrap();
    assert_eq!(db.get(&expected.key).unwrap().unwrap().document, expected);
    drop(db);
    fs::remove_file(source.with_extension("vfy")).unwrap();
    let db = Database::open(&temp.0).unwrap();
    assert_eq!(db.get(&expected.key).unwrap().unwrap().document, expected);
    assert_eq!(fs::read(&source).unwrap(), before_source);
    assert_eq!(fs::read(&idx).unwrap(), before_index);
}

#[test]
fn sealed_index_rejects_an_unopened_payload_block_before_returning_document() {
    let temp = Temp::new();
    let mut expected = document("large");
    expected.text = "x".repeat(700 * 1024);
    let mut db = Database::open(&temp.0).unwrap();
    db.commit(vec![put(expected.clone())]).unwrap();
    db.compact().unwrap();
    // This test specifically covers an old copied-payload cache. SEG05 has no
    // index payload block; source corruption is covered by the address tests.
    {
        db.repack_index_cache(siftwake::IndexCacheLayout::JsonPayloadCopy)
            .unwrap();
        db = Database::open(&temp.0).unwrap();
    }
    db.prepare_open_checks().unwrap();
    drop(db);
    let source = immutable_source(&temp.0);
    let idx = source.with_extension("idx");
    let source_bytes = fs::read(&source).unwrap();
    let mut bytes = fs::read(&idx).unwrap();
    bytes[300 * 1024] ^= 1;
    fs::write(&idx, bytes).unwrap();
    let db = Database::open(&temp.0).unwrap();
    assert!(
        matches!(db.get(&expected.key), Err(Error::Corrupt(message)) if message == "index block checksum mismatch")
    );
    drop(db);
    // A strict reader can rebuild this disposable bad index from the valid source.
    let db = Database::open_with_options(
        &temp.0,
        siftwake::Options {
            check: siftwake::Check::Strict,
            ..siftwake::Options::default()
        },
    )
    .unwrap();
    assert_eq!(db.get(&expected.key).unwrap().unwrap().document, expected);
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
}

#[test]
fn binary_size_limit_and_depth_fail_before_append() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let initial = db.stats().unwrap().log_bytes;
    // One byte over the 32 MiB document limit, in a field.
    let mut d = document("a");
    d.fields.insert(
        "large".into(),
        json!("x".repeat(siftwake::MAX_DOCUMENT_BYTES + 1)),
    );
    assert!(matches!(db.commit(vec![put(d)]), Err(Error::Invalid(_))));
    let mut d = document("a");
    let mut v = json!(null);
    for _ in 0..130 {
        v = json!([v]);
    }
    d.fields.insert("deep".into(), v);
    assert!(matches!(db.commit(vec![put(d)]), Err(Error::Invalid(_))));
    assert_eq!(db.stats().unwrap().log_bytes, initial);
}

/// Key order with an exact count: the checked full path.
fn exact_count(q: &siftwake::Query) -> siftwake::Query {
    let mut q = q.clone();
    q.count = siftwake::Count::Exact;
    q
}
