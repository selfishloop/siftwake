//! Range filters over a field with a different value in every document always
//! equal a brute-force filter, whether the candidates' own fields, the field's
//! order cache or its lists answer them.
use serde_json::{Value, json};
use siftwake::{
    Count, Database, Document, Error, Guard, Hits, Key, Match, Mutation, Options, Query, Range,
    Sort, SortOrder,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("siftwake-range-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Model = BTreeMap<Key, Document>;

fn document(n: u64, round: u64) -> Document {
    // A permutation: every size is different, in no order of the keys.
    let size = (n * 7919 + round) % 100_003;
    let size = match n % 50 {
        7 => None,
        8 => Some(json!("metin")),
        9 => Some(json!(size as f64 + 0.5)),
        10 => Some(json!([size])),
        11 => Some(json!(u64::MAX)),
        12 => Some(json!(i64::MIN)),
        _ if n.is_multiple_of(2) => Some(json!(size)),
        _ => Some(json!(-(size as i64))),
    };
    let mut fields = BTreeMap::from([("n".to_string(), json!(n % 5))]);
    // The same under a name whose order cache is another file.
    fields.extend(size.clone().map(|v| ("mtime".to_string(), v)));
    fields.extend(size.map(|v| ("size".to_string(), v)));
    let half = if n.is_multiple_of(2) {
        "zeytin"
    } else {
        "limon"
    };
    let rare = if n.is_multiple_of(97) { "pusula" } else { "" };
    Document {
        key: Key::new("shared", ["a", "b"][n as usize % 2], &format!("{n:05}")),
        title: String::new(),
        text: format!("kartal {half} {rare} belge{n}"),
        fields,
        links: vec![],
    }
}

fn commit(db: &mut Database, model: &mut Model, documents: impl Iterator<Item = Document>) {
    let documents: Vec<_> = documents.collect();
    model.extend(documents.iter().map(|d| (d.key.clone(), d.clone())));
    let put = |document| Mutation::Put {
        document,
        guard: Guard::Any,
    };
    db.commit(documents.into_iter().map(put).collect::<Vec<_>>())
        .unwrap();
    db.flush().map(drop).unwrap();
}

fn expected(model: &Model, q: &Query) -> Vec<Key> {
    let matches = |d: &&Document| {
        q.collection.as_ref().is_none_or(|c| c == &d.key.collection)
            && q.ranges.iter().all(|r| {
                (d.fields.get(&r.field).and_then(Value::as_i64))
                    .is_some_and(|n| r.min <= n && n <= r.max)
            })
            && q.text.split_whitespace().all(|term| {
                d.text.split_whitespace().any(|word| match q.matching {
                    Match::Word => word == term,
                    Match::Prefix => word.starts_with(term),
                    Match::Substring => word.contains(term),
                })
            })
    };
    let mut found: Vec<_> = model.values().filter(matches).collect();
    if q.sort != Sort::Key {
        let size = |d: &Document| d.fields.get("size").and_then(Value::as_i64);
        found.sort_by_key(|d| {
            let value = size(d).unwrap_or(i64::MIN);
            (std::cmp::Reverse(value), d.key.clone())
        });
    }
    found.into_iter().map(|d| d.key.clone()).collect()
}

fn check(db: &Database, model: &Model) {
    let range = |field: &str, min, max| Range {
        field: field.into(),
        min,
        max,
    };
    let filters = [
        vec![range("size", i64::MIN, i64::MAX)],
        vec![range("size", 50_000, i64::MAX)],
        // The values of documents 5 and 6: both ends count.
        vec![range("size", -39_595, 47_514)],
        vec![range("size", 7919, 7919)],
        vec![range("size", 95_000, 96_000)],
        vec![range("size", 200_000, i64::MAX)],
        vec![
            range("size", -60_000, 60_000),
            range("size", 10_000, 90_000),
        ],
        vec![range("size", -60_000, 60_000), range("n", 1, 2)],
        vec![range("missing", i64::MIN, i64::MAX)],
        vec![range("mtime", i64::MIN, i64::MAX)],
        vec![range("mtime", 50_000, i64::MAX)],
        vec![range("mtime", i64::MIN, -50_000)],
        vec![
            range("mtime", -60_000, 60_000),
            range("size", 10_000, 90_000),
        ],
    ];
    let texts = [
        ("", Match::Word),
        ("kartal", Match::Word),
        ("zeytin", Match::Word),
        ("pusula kartal", Match::Word),
        ("yok", Match::Word),
        ("belge12", Match::Prefix),
        ("elge4", Match::Substring),
        ("arta", Match::Substring),
    ];
    for ranges in &filters {
        for (text, matching) in texts {
            for collection in [None, Some("b".to_string())] {
                let mut q = Query::new("shared");
                (q.text, q.matching, q.hits) = (text.into(), matching, Hits::Keys);
                (q.ranges, q.collection) = (ranges.clone(), collection);
                let by_key = expected(model, &q);
                let field = &db.sorted_fields()[0];
                let newest = Sort::field(field.as_str(), SortOrder::Desc);
                q.sort = newest.clone();
                let by_size = expected(model, &q);
                for (count, sort, offset, limit) in [
                    (Count::Fast, Sort::Key, 0, 3),
                    (Count::Fast, Sort::Key, 0, 100),
                    (Count::Exact, Sort::Key, 0, 50),
                    (Count::Exact, Sort::Key, 40, 1000),
                    (Count::Fast, newest, 0, 50),
                ] {
                    let want = if sort == Sort::Key { &by_key } else { &by_size };
                    (q.count, q.sort, q.offset, q.limit) = (count, sort, offset, limit);
                    let page = db.search(&q).unwrap();
                    let got: Vec<_> = page.hits.iter().map(|h| h.key.clone()).collect();
                    let want_page: Vec<_> = want.iter().skip(offset).take(limit).cloned().collect();
                    assert_eq!(got, want_page, "{q:?}");
                    let total = page.total.count();
                    if page.total.is_exact() {
                        assert_eq!(total, want.len(), "{q:?}");
                    } else {
                        assert!(count == Count::Fast && total <= want.len(), "{q:?}");
                    }
                }
            }
        }
    }
}

fn options(field: &str) -> Options {
    Options {
        sorted_fields: vec![field.into()],
        ..Options::default()
    }
}

#[test]
fn wide_ranges_equal_a_brute_force_filter() {
    filters_equal_the_model("size");
}

#[test]
fn wide_ranges_equal_a_brute_force_filter_with_mtime_sorted() {
    filters_equal_the_model("mtime");
}

fn filters_equal_the_model(field: &str) {
    let t = Temp::new(field);
    let mut model = Model::new();
    let mut db = Database::open_with_options(&t.0, options(field)).unwrap();
    commit(&mut db, &mut model, (0..6000).map(|n| document(n, 0)));
    check(&db, &model);
    // Changed, removed and new documents in further runs.
    commit(
        &mut db,
        &mut model,
        (0..6000).step_by(3).map(|n| document(n, 1)),
    );
    commit(&mut db, &mut model, (6000..6100).map(|n| document(n, 0)));
    let gone: Vec<_> = (0..6000).step_by(7).map(|n| document(n, 0).key).collect();
    gone.iter().for_each(|k| drop(model.remove(k)));
    let delete = |key| Mutation::Delete {
        key,
        guard: Guard::Any,
    };
    db.commit(gone.into_iter().map(delete).collect::<Vec<_>>())
        .unwrap();
    check(&db, &model);
    db.maintain_idle().unwrap();
    check(&db, &model);
    drop(db);
    let open = || Database::open_with_options(&t.0, options(field)).unwrap();
    check(&open(), &model);
    // Values changed in the order caches: found at their first use.
    let mut changed = 0;
    for entry in std::fs::read_dir(&t.0).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if name.ends_with(".order.idx") || name.contains(".sort-") {
            let mut bytes = std::fs::read(&path).unwrap();
            let end = bytes.len() / 2;
            bytes[110..end]
                .iter_mut()
                .step_by(8)
                .for_each(|b| *b ^= 0x55);
            std::fs::write(&path, bytes).unwrap();
            changed += 1;
        }
    }
    assert!(changed > 0);
    check(&open(), &model);
}

#[test]
fn a_damaged_document_is_the_only_one_a_range_leaves_out() {
    let t = Temp::new("damaged");
    let mut model = Model::new();
    let mut db = Database::open(&t.0).unwrap();
    let long = |n| {
        let mut d = document(n, 0);
        d.text += &" kartal zeytin".repeat(40);
        d
    };
    commit(&mut db, &mut model, (0..3000).map(long));
    db.maintain_idle().unwrap();
    let mut q = Query::new("shared");
    (q.text, q.matching, q.hits) = ("kartal".into(), Match::Word, Hits::Keys);
    q.ranges = vec![Range {
        field: "size".into(),
        min: 0,
        max: i64::MAX,
    }];
    let keys = |db: &Database, q: &Query| -> Vec<Key> {
        let page = db.search(q).unwrap();
        page.hits.into_iter().map(|h| h.key).collect()
    };
    let want: Vec<_> = expected(&model, &q).into_iter().take(50).collect();
    assert_eq!(keys(&db, &q), want);
    drop(db);
    let source = std::fs::read_dir(&t.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "swdb"))
        .max_by_key(|p| p.metadata().unwrap().len())
        .unwrap();
    let mut bytes = std::fs::read(&source).unwrap();
    // The first document, which the query looks at first.
    // Its payload follows the frame's header (24 bytes), checkpoint byte, change
    // count, tag and length.
    let frame = bytes.windows(4).position(|w| w == b"TXN2").unwrap();
    bytes[frame + 34 + 20] ^= 0x20;
    std::fs::write(&source, &bytes).unwrap();
    let db = Database::open(&t.0).unwrap();
    model.remove(&want[0]);
    let sound: Vec<_> = expected(&model, &q).into_iter().take(50).collect();
    assert_eq!(keys(&db, &q), sound);
    assert_eq!(db.search(&q).unwrap().damaged_skipped, 1);
    assert!(matches!(db.get(&want[0]), Err(Error::Damaged(_))));
}
