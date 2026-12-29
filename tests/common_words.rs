//! First pages of words that many documents hold: their lists are read bit by
//! bit, also when none of the first documents may be shown.
use siftwake::{
    Count, Database, Document, Guard, Hits, Key, Match, Mutation, Query, Range, Sort, SortOrder,
};
use std::collections::BTreeMap;

const RECORDS: u32 = 24_000;

fn key(n: u32) -> Key {
    Key::new("shared", "files", &format!("{n:06}"))
}
/// Words whose lists take every form: dense, in runs, sparse and of all.
fn text(n: u32) -> String {
    let mut text = String::from("hepsi");
    let odd = n.wrapping_mul(2_654_435_761) >> 16;
    for (word, holds) in [
        ("yarısı", odd.is_multiple_of(2)),
        ("onda", odd.is_multiple_of(10)),
        ("yüzde", odd.is_multiple_of(100)),
        ("öbek", n / 700 % 3 == 1),
        ("son", n >= RECORDS - 40),
    ] {
        if holds {
            text = text + " " + word;
        }
    }
    text
}
fn put(n: u32, text: String) -> Mutation {
    Mutation::Put {
        document: Document {
            key: key(n),
            title: String::new(),
            text,
            fields: [("mtime".to_string(), (n * 7919 % 100_003).into())].into(),
            links: vec![],
        },
        guard: Guard::Any,
    }
}

fn check(db: &Database, model: &BTreeMap<u32, String>, stage: &str) {
    for word in ["hepsi", "yarısı", "onda", "yüzde", "öbek", "son", "yok"] {
        for min in [None, Some(90_000)] {
            let want: Vec<Key> = (model.iter())
                .filter(|(n, text)| {
                    text.split(' ').any(|w| w == word)
                        && min.is_none_or(|min| i64::from(**n * 7919 % 100_003) >= min)
                })
                .map(|(n, _)| key(*n))
                .collect();
            for limit in [1, 10, 200] {
                let mut q = Query::new("shared");
                (q.text, q.matching, q.hits) = (word.into(), Match::Word, Hits::Keys);
                q.limit = limit;
                q.ranges = (min.iter())
                    .map(|&min| Range {
                        field: "mtime".into(),
                        min,
                        max: i64::MAX,
                    })
                    .collect();
                let context = format!("{stage}: {word} {min:?} {limit}");
                let first = &want[..want.len().min(limit)];
                let keys = |q: &Query| -> Vec<Key> {
                    let page = db.search(q).unwrap();
                    assert!(page.total.count() <= want.len(), "{context}");
                    page.hits.into_iter().map(|h| h.key).collect()
                };
                assert_eq!(keys(&q), first, "{context}");
                q.count = Count::Exact;
                assert_eq!(keys(&q), first, "{context} exact");
                assert_eq!(db.search(&q).unwrap().total.count(), want.len());
                q.count = Count::Fast;
                q.sort = Sort::field("mtime", SortOrder::Desc);
                assert_eq!(keys(&q).len(), first.len(), "{context} by date");
            }
        }
    }
}

#[test]
fn first_pages_of_common_words_equal_the_documents() {
    let dir = std::env::temp_dir().join(format!("siftwake-common-words-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut db = Database::open(&dir).unwrap();
    let mut model: BTreeMap<u32, String> = (0..RECORDS).map(|n| (n, text(n))).collect();
    for from in (0..RECORDS).step_by(8000) {
        db.commit(
            (from..from + 8000)
                .map(|n| put(n, text(n)))
                .collect::<Vec<_>>(),
        )
        .unwrap();
    }
    db.merge_all().unwrap();
    db.maintain_idle().unwrap();
    check(&db, &model, "one file");
    // Most of the list is hidden: the first pages lie far behind its start.
    for from in (0..RECORDS - 3000).step_by(7000) {
        let batch = (from..from + 7000).map(|n| {
            model.remove(&n);
            Mutation::Delete {
                key: key(n),
                guard: Guard::Any,
            }
        });
        db.commit(batch.collect::<Vec<_>>()).unwrap();
    }
    for n in [RECORDS - 5, 3] {
        model.insert(n, "onda".into());
        db.commit(vec![put(n, "onda".into())]).unwrap();
    }
    check(&db, &model, "deleted");
    db.maintain_idle().unwrap();
    check(&db, &model, "after maintenance");
    drop(db);
    check(&Database::open(&dir).unwrap(), &model, "reopened");
    std::fs::remove_dir_all(&dir).unwrap();
}
