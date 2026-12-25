//! SEG07: the front-coded directory gives back every record and term, fails
//! closed when damaged, and databases with SEG06 indexes go on working.
use super::compact::{self, FrontRecords, FrontTerms, Layout};
use super::*;
use crate::reclaim::tests::Temp;
use crate::{Database, Document, Guard, Mutation, Options, Query};

fn terms() -> Vec<Term> {
    let mut all = std::collections::BTreeSet::new();
    let text = String::from;
    for scope in ["", "s", "shared"] {
        all.insert(Term::Scope(scope.into()));
        for collection in ["", "belge", "東京"] {
            let (s, c) = (|| scope.into(), || collection.into());
            all.insert(Term::Collection(s(), c()));
            for n in 0..150i64 {
                let v = n * n * n * 977 - 40_000_000;
                all.insert(Term::Numeric(s(), c(), text("size"), v));
                all.insert(Term::Exact(s(), c(), text("size"), v.to_string()));
                all.insert(Term::Link(Key::new(scope, collection, &format!("d{n}"))));
            }
            for v in [i64::MIN, -1, 0, 1, 255, 256, i64::MAX] {
                all.insert(Term::Numeric(s(), c(), text("mtime"), v));
            }
            // Pages that end by their size.
            for n in 0..4 {
                let long = format!("{n}{}", "ş🦀".repeat(3000));
                all.insert(Term::Exact(s(), c(), text("uzun"), long));
            }
            all.insert(Term::Gram(s(), text("abc")));
        }
    }
    all.into_iter().collect()
}

#[test]
fn every_page_decodes_on_its_own_and_every_damage_is_an_error_or_another_value() {
    let mut coder = FrontTerms::default();
    let (mut pages, mut entry): (Vec<(Vec<u8>, Vec<_>)>, _) = (vec![], vec![]);
    let mut offset = HEADER_SIZE;
    for (n, term) in terms().into_iter().enumerate() {
        let mut posting = Posting::raw(offset, 1 + n as u32 % 300);
        posting.len = 1 + n as u32 * 7 % 900;
        offset += u64::from(posting.len);
        let mut bytes = vec![];
        encode_term(&term, &mut bytes).unwrap();
        if coder.encode(&bytes, posting, &mut entry) {
            pages.push(Default::default());
        }
        let page = pages.last_mut().unwrap();
        page.0.extend_from_slice(&entry);
        page.1.push((term, posting));
    }
    assert!(pages.len() > 20);
    assert!(pages.iter().any(|p| p.1.len() == term_pages::PAGE_TERMS));
    assert!(
        pages
            .iter()
            .any(|p| p.1.len() < 5 && p.0.len() > term_pages::PAGE_BYTES)
    );
    for (bytes, values) in &pages {
        let decoded = compact::decode_page(bytes, values.len(), Layout::Front).unwrap();
        assert_eq!(&decoded, values);
    }
    let (mut stored, mut plain) = (0, vec![]);
    for (bytes, values) in pages.iter().filter(|p| p.1.len() > 100) {
        stored += bytes.len();
        for (term, posting) in values {
            compact::write_posting(&mut plain, term, *posting, true).unwrap();
        }
    }
    assert!(stored * 2 < plain.len(), "{stored} of {}", plain.len());

    let (bytes, values) = pages.iter().find(|p| p.0.len() < 4000).unwrap();
    let decode = |b: &[u8], n| compact::decode_page(b, n, Layout::Front);
    for cut in 0..bytes.len() {
        assert!(decode(&bytes[..cut], values.len()).is_err(), "cut {cut}");
    }
    assert!(decode(bytes, values.len() - 1).is_err());
    assert!(decode(bytes, values.len() + 1).is_err());
    for at in 0..bytes.len() {
        for bit in 0..8 {
            let mut bad = bytes.clone();
            bad[at] ^= 1 << bit;
            // Never a panic or a large allocation; the page CRC finds the rest.
            let _ = decode(&bad, values.len());
        }
    }
}

fn put(n: usize, version: usize) -> Mutation {
    let id = |n: usize| Key::new("shared", "belge", &format!("{n:05}"));
    Mutation::Put {
        document: Document {
            key: id(n),
            title: format!("başlık {n}"),
            text: format!("ortak metin{} surum{version}", n % 17),
            fields: BTreeMap::from([
                ("size".into(), ((n * 7919) as i64 - 900_000).into()),
                ("owner".into(), format!("kisi-{}", n % 400).into()),
                ("mtime".into(), (1_700_000_000 + n as i64 % 90).into()),
            ]),
            links: vec![id(n / 2)],
        },
        guard: Guard::Any,
    }
}
fn delete(n: usize) -> Mutation {
    Mutation::Delete {
        key: Key::new("shared", "belge", &format!("{n:05}")),
        guard: Guard::Any,
    }
}
fn answers(db: &Database) -> Vec<Vec<String>> {
    let mut queries = vec![];
    let base = || {
        let mut q = Query::new("shared");
        q.limit = 1000;
        q
    };
    for text in ["ortak", "metin3", "surum1", "etin1"] {
        let mut q = base();
        q.text = text.into();
        queries.push(q);
    }
    for owner in ["kisi-3", "kisi-399", "kisi-400"] {
        let mut q = base();
        q.exact.insert("owner".into(), owner.into());
        queries.push(q);
    }
    for (min, max) in [(i64::MIN, -1), (0, 100_000), (-900_000, -900_000), (7, 7)] {
        let mut q = base();
        q.ranges.push(crate::Range {
            field: "size".into(),
            min,
            max,
        });
        queries.push(q);
    }
    let mut linked = base();
    linked.linked_to = Some(Key::new("shared", "belge", "00500"));
    queries.push(linked);
    queries
        .iter()
        .map(|q| {
            let page = db.search(q).unwrap();
            page.hits.iter().map(|h| h.key.id.clone()).collect()
        })
        .collect()
}
fn indexes(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let name = p.file_name().unwrap().to_str().unwrap();
            name.starts_with("run-") && name.matches('.').count() == 1 && name.ends_with(".idx")
        })
        .collect();
    paths.sort();
    paths
}
fn magic(path: &Path) -> [u8; 8] {
    std::fs::read(path).unwrap()[..8].try_into().unwrap()
}
/// The index file of 0.3.6: the same postings with a SEG06 directory.
fn to_seg06(path: &Path) {
    let index = DiskIndex::open(path, None).unwrap();
    let bytes = std::fs::read(path).unwrap();
    let footer = &bytes[bytes.len() - FOOTER_SIZE as usize..];
    let offset = u64::from_le_bytes(footer[8..16].try_into().unwrap());
    let mut old = bytes[..offset as usize].to_vec();
    old[..8].copy_from_slice(compact::PACKED_MAGIC);
    let (mut entries, mut count) = (vec![], 0);
    let mut cursor = index.term_cursor();
    while let Some((term, posting)) = cursor.next().unwrap() {
        compact::write_posting(&mut entries, &term, posting, true).unwrap();
        count += 1;
    }
    drop(cursor);
    compact::write_directory_header(&mut old, true, index.len(), count).unwrap();
    for id in 0..index.len() as u32 {
        compact::write_record(&mut old, &index.record(id).unwrap()).unwrap();
    }
    drop(index);
    old.extend_from_slice(&entries);
    let mut footer = Layout::Packed.footer().to_vec();
    footer.extend_from_slice(&offset.to_le_bytes());
    footer.extend_from_slice(&(old.len() as u64 - offset).to_le_bytes());
    footer.extend_from_slice(&crc(&old).to_le_bytes());
    footer.extend_from_slice(&crc(&footer).to_le_bytes());
    old.extend_from_slice(&footer);
    std::fs::write(path, old).unwrap();
}

#[test]
fn seg06_databases_open_and_merge_into_smaller_seg07_indexes() {
    let dir = Temp::new();
    let options = || Options {
        streamed_wal_layer: false,
        ..Options::default()
    };
    let expected = {
        let mut db = Database::open_with_options(&dir.0, options()).unwrap();
        db.commit((0..1500).map(|n| put(n, 0))).unwrap();
        let second = (1000..2000).map(|n| put(n, 1));
        db.commit(second.chain((0..60).map(delete))).unwrap();
        db.flush().unwrap();
        answers(&db)
    };
    assert!(expected.iter().filter(|a| !a.is_empty()).count() >= 8);
    let paths = indexes(&dir.0);
    assert!(!paths.is_empty());
    for path in &paths {
        assert_eq!(&magic(path), compact::FRONT_MAGIC);
        let new = std::fs::metadata(path).unwrap().len();
        to_seg06(path);
        assert_eq!(&magic(path), compact::PACKED_MAGIC);
        let old = std::fs::metadata(path).unwrap().len();
        assert!(new * 5 < old * 2, "{new} of {old}");
    }
    for check in [crate::Check::Strict, crate::Check::default()] {
        let db = Database::open_with_options(&dir.0, Options { check, ..options() }).unwrap();
        assert_eq!(answers(&db), expected);
    }
    // Read as they were, not rebuilt.
    assert!(
        indexes(&dir.0)
            .iter()
            .all(|p| &magic(p) == compact::PACKED_MAGIC)
    );
    let mut db = Database::open_with_options(&dir.0, options()).unwrap();
    db.commit(vec![put(1999, 1), delete(5)]).unwrap();
    db.compact().unwrap();
    db.wait_for_compaction().unwrap();
    db.maintain_idle().unwrap();
    assert_eq!(answers(&db), expected);
    db.check_integrity().unwrap();
    drop(db);
    let db = Database::open(&dir.0).unwrap();
    assert_eq!(answers(&db), expected);
    assert!(
        indexes(&dir.0)
            .iter()
            .any(|p| &magic(p) == compact::FRONT_MAGIC)
    );
}

/// A SEG07 record keeps the distance to the payload before, so payloads must
/// be in file order.
#[test]
fn records_refuse_an_offset_before_the_last_payload() {
    let record = |n: u64, offset| Record {
        key: Key::new("s", "c", &format!("{n:04}")),
        offset,
        len: 10,
        checksum: 7,
        version: n + 1,
        deleted: false,
    };
    let mut records = FrontRecords::default();
    let mut out = vec![];
    records.write(&mut out, &record(0, 42)).unwrap();
    records.write(&mut out, &record(1, 60)).unwrap();
    assert!(records.write(&mut out, &record(2, 69)).is_err());
}
