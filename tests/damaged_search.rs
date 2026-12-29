//! A search that meets documents whose bytes no longer match their checksum
//! leaves them out, says how many, and answers for every other document.
use serde_json::json;
use siftwake::{
    Count, Database, Document, Error, Guard, Hits, Key, Match, Mutation, Options, Query, Sort,
    SortOrder,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let p =
            std::env::temp_dir().join(format!("siftwake-damaged-{name}-{}", std::process::id()));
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
const DOCUMENTS: usize = 2000;

fn document(n: usize, round: usize) -> Document {
    Document {
        key: Key::new("shared", "a", &format!("{n:05}")),
        title: format!("belge {n}"),
        // Found in the source file by its marker; too short to be compressed.
        text: format!("<{n:05}-{round}> kartal zeytin{}", n % 3),
        fields: BTreeMap::from([("mtime".to_string(), json!((n * 7919) % 100_003))]),
        links: vec![],
    }
}
fn commit(db: &mut Database, model: &mut Model, documents: impl Iterator<Item = Document>) {
    let documents: Vec<_> = documents.collect();
    model.extend(documents.iter().map(|d| (d.key.clone(), d.clone())));
    let puts = documents.into_iter().map(|document| {
        Ok(Mutation::Put {
            document,
            guard: Guard::Any,
        })
    });
    db.commit(puts).unwrap();
}
fn open(dir: &Path) -> Database {
    let options = Options {
        sorted_fields: vec!["mtime".into()],
        ..Options::default()
    };
    Database::open_with_options(dir, options).unwrap()
}
/// Changes one byte in the text of each document, wherever it is stored.
fn damage(dir: &Path, which: &BTreeSet<usize>) {
    let mut done = BTreeSet::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "swdb") {
            continue;
        }
        let mut bytes = std::fs::read(&path).unwrap();
        let starts: Vec<_> = (0..bytes.len().saturating_sub(9))
            .filter(|&at| bytes[at] == b'<' && bytes[at + 6] == b'-' && bytes[at + 8] == b'>')
            .collect();
        for at in starts {
            let n = std::str::from_utf8(&bytes[at + 1..at + 6]).unwrap();
            let n = n.parse().unwrap();
            if which.contains(&n) {
                bytes[at + 7] ^= 1;
                done.insert(n);
            }
        }
        std::fs::write(&path, &bytes).unwrap();
    }
    assert_eq!(&done, which);
}

/// Every way to search, compared with the documents that are left.
fn compare(db: &Database, model: &Model, skipped: usize) {
    let mut queries = Vec::new();
    for (text, matching) in [
        ("", Match::Word),
        ("kartal", Match::Word),
        ("zeyt", Match::Prefix),
        ("artal", Match::Substring),
        ("zeytin1", Match::Word),
    ] {
        for hits in [Hits::Full, Hits::Keys] {
            for (count, offset, limit) in [
                (Count::Fast, 0, 50),
                (Count::Exact, 0, 50),
                (Count::Exact, 300, 1000),
            ] {
                let mut q = Query::new("shared");
                (q.text, q.matching, q.hits) = (text.into(), matching, hits);
                (q.count, q.offset, q.limit) = (count, offset, limit);
                queries.push(q);
            }
            for order in [SortOrder::Desc, SortOrder::Asc] {
                let mut q = Query::new("shared");
                (q.text, q.matching, q.hits) = (text.into(), matching, hits);
                q.sort = Sort::field("mtime", order);
                q.limit = 50;
                queries.push(q);
            }
        }
    }
    for q in &queries {
        let mut want: Vec<_> = model
            .values()
            .filter(|d| d.text.contains(&q.text))
            .collect();
        if let Sort::Field { order, .. } = &q.sort {
            want.sort_by_key(|d| {
                let at = d.fields["mtime"].as_i64().unwrap();
                match order {
                    SortOrder::Asc => at,
                    SortOrder::Desc => -at,
                }
            });
        }
        let total = want.len();
        let page = db.search(q).unwrap();
        let got: Vec<_> = page.hits.iter().map(|h| &h.key).collect();
        let want: Vec<_> = want.iter().skip(q.offset).take(q.limit).collect();
        assert_eq!(
            got,
            want.iter().map(|d| &d.key).collect::<Vec<_>>(),
            "{q:?}"
        );
        if q.hits == Hits::Full {
            assert!(
                page.hits
                    .iter()
                    .zip(&want)
                    .all(|(h, d)| h.document.as_ref() == Some(**d))
            );
        }
        if q.count == Count::Exact {
            assert_eq!(page.total.count(), total, "{q:?}");
        }
        assert_eq!(page.damaged_skipped, skipped, "{q:?}");
    }
}

fn run(name: &str, which: BTreeSet<usize>) {
    let t = Temp::new(name);
    let mut model = Model::new();
    let mut db = open(&t.0);
    commit(&mut db, &mut model, (0..DOCUMENTS).map(|n| document(n, 0)));
    db.maintain_idle().unwrap();
    drop(db);
    damage(&t.0, &which);
    let sound: Model = (model.iter())
        .filter(|(k, _)| !which.contains(&k.id.parse().unwrap()))
        .map(|(k, d)| (k.clone(), d.clone()))
        .collect();

    // Reading all of them first, then every search agrees at once.
    let mut db = open(&t.0);
    let mut all = Query::new("shared");
    (all.count, all.limit) = (Count::Exact, 1000);
    for offset in [0, 1000] {
        all.offset = offset;
        db.search(&all).unwrap();
    }
    compare(&db, &sound, which.len());
    let reader = db.snapshot_reader().unwrap();
    let old = reader.acquire().unwrap();
    for n in &which {
        let key = Key::new("shared", "a", &format!("{n:05}"));
        assert!(matches!(db.get(&key), Err(Error::Damaged(_))));
    }

    // Written again, they are back; the older snapshot stays as it was.
    let mut now = sound.clone();
    commit(&mut db, &mut now, which.iter().map(|&n| document(n, 1)));
    compare(&db, &now, 0);
    let page = old.search(&all).unwrap();
    assert_eq!(page.damaged_skipped, which.len());
    assert_eq!(page.total.count(), sound.len());
    let view = reader.acquire().unwrap();
    assert_eq!(view.search(&all).unwrap().total.count(), DOCUMENTS);
}

#[test]
fn one_damaged_document_is_left_out() {
    run("one", BTreeSet::from([1234]));
}
#[test]
fn many_damaged_documents_are_left_out() {
    run("scattered", (0..DOCUMENTS).step_by(7).collect());
    run("together", (400..900).collect());
}
#[test]
fn a_page_the_damage_cuts_into_is_filled_from_the_rest() {
    // The first page's documents, in key order and in both field orders.
    let t = Temp::new("page");
    let mut model = Model::new();
    let mut db = open(&t.0);
    commit(&mut db, &mut model, (0..DOCUMENTS).map(|n| document(n, 0)));
    db.maintain_idle().unwrap();
    drop(db);
    let which: BTreeSet<_> = (0..40).collect();
    damage(&t.0, &which);
    let db = open(&t.0);
    let mut q = Query::new("shared");
    (q.text, q.matching) = ("kartal".into(), Match::Word);
    let page = db.search(&q).unwrap();
    let got: Vec<_> = page.hits.iter().map(|h| h.key.id.clone()).collect();
    let want: Vec<_> = (40..40 + q.limit).map(|n| format!("{n:05}")).collect();
    assert_eq!((got, page.damaged_skipped), (want, 40));
}
