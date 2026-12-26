//! Every page by relevance is the start of the list of all matching documents
//! scored from their own text.
use super::*;
use crate::reclaim::tests::Temp;
use crate::{Hits, Match, Range};

const VOCABULARY: [&str; 30] = [
    "ve",
    "bir",
    "Veri",
    "verim",
    "vergi",
    "birlik",
    "Biri",
    "kar",
    "kartal",
    "KARAR",
    "ışık",
    "IŞIK",
    "e-posta",
    "posta",
    "postacı",
    "3.5",
    "35",
    "c++",
    "İstanbul'un",
    "istanbul",
    "rapor",
    "raporlar",
    "sanat",
    "a",
    "ab",
    "abc",
    "東京",
    "çıkacağını",
    "(ek)",
    "eposta",
];
struct Random(u64);
impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 = (self.0)
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % below
    }
    /// The first words of the vocabulary are the most frequent.
    fn text(&mut self, words: usize) -> String {
        let mut out = String::new();
        for _ in 0..words {
            let n = self.next(VOCABULARY.len()).min(self.next(VOCABULARY.len()));
            out.push_str(VOCABULARY[n]);
            if self.next(12) == 0 {
                out.push_str(&format!(" ve{}", self.next(4000)));
            }
            out.push(if self.next(9) == 0 { '\n' } else { ' ' });
        }
        out
    }
    fn put(&mut self, id: usize) -> Mutation {
        let mut fields = BTreeMap::new();
        fields.insert("n".into(), serde_json::json!(id as i64));
        fields.insert("kind".into(), serde_json::json!(self.next(3)));
        // Many equal documents: their order is by key.
        let words = [1, 2, 2, 5, 20, 90][self.next(6)];
        let title_words = [0, 0, 1, 3][self.next(4)];
        Mutation::Put {
            document: crate::Document {
                key: Key::new("shared", ["mail", "files"][id % 2], &format!("{id:05}")),
                title: self.text(title_words),
                text: self.text(words),
                fields,
                links: if id.is_multiple_of(5) {
                    vec![Key::new("shared", "targets", "anchor")]
                } else {
                    vec![]
                },
            },
            guard: Guard::Any,
        }
    }
    fn delete(id: usize) -> Mutation {
        Mutation::Delete {
            key: Key::new("shared", ["mail", "files"][id % 2], &format!("{id:05}")),
            guard: Guard::Any,
        }
    }
}
const TEXTS: [&str; 34] = [
    "ve",
    "bir",
    "veri",
    "v",
    "a",
    "ab",
    "zzz",
    "ışık",
    "35",
    "ve1",
    "rapor",
    "ve bir",
    "bir ve",
    "ve veri",
    "kar ab",
    "a v",
    "ist sanat",
    "rapor çık",
    "zzz ve",
    "ve ve",
    "ve bir kar",
    "a b v",
    "ve bir kar rapor",
    "a b v k",
    "ve bir kar rapor sanat",
    "a b v k p r",
    "e-posta",
    "e-pos",
    "c++",
    "3.5 ve",
    "stanbul'u",
    "-posta ve",
    "東 a",
    "osta e",
];
fn queries() -> Vec<Query> {
    let mut out = Vec::new();
    for (n, text) in TEXTS.iter().enumerate() {
        for matching in [Match::Prefix, Match::Substring, Match::Word] {
            let base = Query {
                text: (*text).into(),
                matching,
                sort: Sort::Relevance,
                hits: Hits::Keys,
                ..Query::new("shared")
            };
            for limit in [1, 10, 200] {
                out.push(Query {
                    limit,
                    ..base.clone()
                });
            }
            let mut q = Query {
                limit: 10,
                ..base.clone()
            };
            match n % 5 {
                0 => q.collection = Some("mail".into()),
                1 => {
                    q.exact.insert("kind".into(), serde_json::json!(1));
                }
                2 => q.ranges.push(Range {
                    field: "n".into(),
                    min: 100,
                    max: 700,
                }),
                3 => q.linked_to = Some(Key::new("shared", "targets", "anchor")),
                _ => {
                    q.offset = 15;
                    q.count = Count::Exact;
                }
            }
            out.push(q);
        }
    }
    out
}
/// All matches in key order, by the exact path.
fn matches(db: &Database, q: &Query) -> Vec<Key> {
    let mut out = Vec::new();
    loop {
        let page = db
            .search_exact(
                &Query {
                    sort: Sort::Key,
                    offset: out.len(),
                    limit: 1000,
                    ..q.clone()
                },
                None,
            )
            .unwrap();
        let more = page.hits.len() == 1000;
        out.extend(page.hits.into_iter().map(|h| h.key));
        if !more {
            return out;
        }
    }
}
fn check(db: &Database, state: &str) {
    check_these(db, state, queries());
}
thread_local! {
    /// How `every_document` gathers, whatever the number of documents.
    pub(super) static SORTED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Whether the terms count as broad, whatever the size of their lists.
    pub(super) static BROAD: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}
/// The page and the search without shortcuts gather in different ways, in turn.
fn check_these(db: &Database, state: &str, queries: Vec<Query>) {
    let mut folded: BTreeMap<Key, (String, String)> = BTreeMap::new();
    for (n, q) in queries.into_iter().enumerate() {
        let context = format!("{state}: {q:?}");
        let (terms, checked) = terms_of(&q);
        let all = matches(db, &q);
        SORTED.set(Some(n % 2 == 0));
        BROAD.set(Some(false));
        let page = db.search(&q).unwrap();
        BROAD.set(Some(true));
        let broad = db.search(&q).unwrap();
        BROAD.set(None);
        let text = |page: &crate::Page| format!("{page:?}");
        assert_eq!(text(&broad), text(&page), "broad, {context}");
        SORTED.set(Some(n % 2 == 1));
        let mut top = Top::new(&db.runs, q.offset + q.limit);
        let weights = db
            .relevance_top(&q, &terms, &checked, &mut top, None, true)
            .unwrap();
        SORTED.set(None);
        let names: Vec<_> = terms.iter().map(|t| (t.text.as_str(), t.parts)).collect();
        let mut want: Vec<(Reverse<i32>, Key)> = (all.iter())
            .map(|key| {
                let (title, text) = folded.entry(key.clone()).or_insert_with(|| {
                    let d = db.get(key).unwrap().unwrap().document;
                    (crate::index::fold(&d.title), crate::index::fold(&d.text))
                });
                let scores = document_scores(title, text, &names);
                let points = scores.into_iter().zip(&weights);
                let points = points.map(|(s, w)| w.document(s).expect(&context)).sum();
                (Reverse(points), key.clone())
            })
            .collect();
        want.sort();
        let start = want.iter().take(q.offset + q.limit);
        let every: Vec<_> = (0..top.entries.len())
            .map(|n| {
                (
                    Reverse(top.entries[n].points),
                    (*top.key(n).unwrap()).clone(),
                )
            })
            .collect();
        assert!(every.iter().eq(start.clone()), "every, {context}");
        let got: Vec<&Key> = page.hits.iter().map(|h| &h.key).collect();
        let want_page: Vec<&Key> = start.skip(q.offset).map(|w| &w.1).collect();
        assert_eq!(got, want_page, "{context}");
        let k = q.offset + q.limit;
        let total = if q.count == Count::Exact || all.len() < k {
            MatchTotal::Exact(all.len())
        } else {
            MatchTotal::AtLeast(k)
        };
        assert_eq!(page.total, total, "{context}");
    }
}

#[test]
fn pages_are_the_best_of_all_matches() {
    let temp = Temp::new();
    let options = Options {
        streamed_wal_layer: true,
        ..Options::default()
    };
    let mut db = Database::open_with_options(&temp.0, options).unwrap();
    let mut random = Random(11);
    check(&db, "empty");
    db.commit((0..900).map(|id| random.put(id)).collect::<Vec<_>>())
        .unwrap();
    db.flush().unwrap();
    check(&db, "one run");
    for round in 0..3 {
        let batch: Vec<_> = (0..150)
            .map(|n| {
                let id = (n * 11 + round * 400) % 1300;
                if n % 6 == 0 {
                    Random::delete(id)
                } else {
                    random.put(id)
                }
            })
            .collect();
        if round < 2 {
            db.commit(batch).unwrap();
            db.flush().unwrap();
        } else {
            for some in batch.chunks(15) {
                db.commit(some.to_vec()).unwrap();
            }
        }
    }
    assert!(db.runs.len() > 1);
    assert!(!db.shadow.is_empty());
    check(&db, "runs and light layer");
    // The oldest run without its dictionary: read from the documents.
    let path = db.runs[0]
        .source
        .path(&temp.0, crate::segment::words::SUFFIX);
    db.runs[0].index.mark_damaged(crate::segment::DAMAGED_WORDS);
    check(&db, "no dictionary in one run");
    assert!(path.exists());
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    check(&db, "after maintenance");
    assert!(db.runs.iter().all(|r| r.index.word_index().is_some()));
}

/// Words with the term far apart in the dictionary, some side by side, and
/// more of them than fit one read.
#[test]
fn parts_of_words_all_over_a_large_dictionary() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let mut random = Random(21);
    let word = |random: &mut Random| {
        let letter = |n: usize| char::from(b'a' + n as u8);
        let mut w: String = (0..4).map(|_| letter(random.next(26))).collect();
        match random.next(200) {
            0 => w.push_str("kovan"),
            1 => w.insert_str(1, "peteği"),
            2 => w = format!("arı{}", random.next(9000)),
            3 => w = ["kovan", "arı", "peteği", "bal"][random.next(4)].into(),
            4..20 => w.push_str("bal"),
            _ => {}
        }
        w
    };
    let documents = (0..500).map(|id| Mutation::Put {
        document: crate::Document {
            key: Key::new("shared", "files", &format!("{id:05}")),
            title: word(&mut random),
            text: (0..120).map(|_| word(&mut random) + " ").collect(),
            fields: BTreeMap::new(),
            links: vec![],
        },
        guard: Guard::Any,
    });
    let documents: Vec<_> = documents.collect();
    db.commit(documents).unwrap();
    db.flush().unwrap();
    let mut queries = Vec::new();
    for matching in [Match::Substring, Match::Prefix, Match::Word] {
        for text in [
            "kovan",
            "peteği",
            "bal",
            "arı",
            "ba",
            "l",
            "kovan bal",
            "bal arı",
            "arı peteği bal",
            "kovan bal arı",
            "a ba bal",
            "ova ete al arı",
        ] {
            for limit in [1, 10, 300] {
                queries.push(Query {
                    text: text.into(),
                    matching,
                    limit,
                    sort: Sort::Relevance,
                    ..Query::new("shared")
                });
            }
        }
    }
    check_these(&db, "scan of the words", queries.clone());
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    let words = db.runs[0].index.word_index().unwrap();
    assert!(words.has_grams());
    check_these(&db, "letter groups", queries);
}

#[test]
fn a_page_of_equal_scores_is_in_key_order_across_runs() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let put = |id: usize| Mutation::Put {
        document: crate::Document {
            key: Key::new("shared", "files", &format!("{id:05}")),
            title: String::new(),
            text: "ve bir".into(),
            fields: BTreeMap::new(),
            links: vec![],
        },
        guard: Guard::Any,
    };
    for part in 0..3 {
        db.commit(
            (0..900)
                .filter(|n| n % 3 == 2 - part)
                .map(put)
                .collect::<Vec<_>>(),
        )
        .unwrap();
    }
    for text in ["ve", "ve bir", "v", "v b", "ve b"] {
        for offset in [0, 7, 300] {
            let q = Query {
                text: text.into(),
                sort: Sort::Relevance,
                offset,
                ..Query::new("shared")
            };
            let got: Vec<String> = (db.search(&q).unwrap().hits.into_iter())
                .map(|h| h.key.id)
                .collect();
            let want: Vec<String> = (offset..offset + 50).map(|n| format!("{n:05}")).collect();
            assert_eq!(got, want, "{text} {offset}");
        }
    }
}

#[test]
fn many_terms_and_limits() {
    let temp = Temp::new();
    let mut db = Database::open(&temp.0).unwrap();
    let mut random = Random(3);
    db.commit((0..300).map(|id| random.put(id)).collect::<Vec<_>>())
        .unwrap();
    let long: Vec<String> = (0..900).map(|n| format!("{}", n % 700)).collect();
    let q = |text: &str, offset, limit| Query {
        text: text.into(),
        sort: Sort::Relevance,
        offset,
        limit,
        ..Query::new("shared")
    };
    assert_eq!(db.search(&q(&long.join(" "), 0, 10)).unwrap().hits.len(), 0);
    for (offset, limit) in [(0, 0), (0, 1001), (4000, 97)] {
        let r = db.search(&q("ve", offset, limit));
        assert!(matches!(r, Err(Error::Invalid(_))), "{offset} {limit}");
    }
    // Nothing to score by: key order.
    let by_key = Query {
        sort: Sort::Key,
        ..q("", 0, 10)
    };
    let keys = |q: &Query| -> Vec<Key> {
        let hits = db.search(q).unwrap().hits;
        hits.into_iter().map(|h| h.key).collect()
    };
    assert_eq!(keys(&q("", 0, 10)), keys(&by_key));
    let token = CancelToken::new();
    token.cancel();
    let stopped = db.search_cancellable(&q("ve", 0, 10), &token);
    assert!(matches!(stopped, Err(Error::Cancelled)));
}
