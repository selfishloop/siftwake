//! `Sort::Relevance` against the scoring rule written out a second time, from
//! the texts alone: no engine code beyond the public API.
use siftwake::{Database, Document, Guard, Key, Match, MatchTotal, Mutation, Query, Sort};
use std::collections::BTreeMap;
use std::path::PathBuf;

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let p =
            std::env::temp_dir().join(format!("siftwake-relevance-{name}-{}", std::process::id()));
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
fn put(id: usize, title: &str, text: &str) -> Mutation {
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", &format!("{id:05}")),
            title: title.into(),
            text: text.into(),
            fields: BTreeMap::new(),
            links: vec![],
        },
        guard: Guard::Any,
    }
}
fn search(db: &Database, text: &str, matching: Match, limit: usize) -> Vec<usize> {
    let q = Query {
        text: text.into(),
        matching,
        limit,
        sort: Sort::Relevance,
        ..Query::new("shared")
    };
    let hits = db.search(&q).unwrap().hits.into_iter();
    hits.map(|h| h.key.id.parse().unwrap()).collect()
}

#[test]
fn whole_words_titles_short_texts_and_repeats_come_first() {
    let t = Temp::new("order");
    let mut db = Database::open(&t.0).unwrap();
    let filler = "bos ".repeat(600);
    db.commit(vec![
        put(1, "", "raporlar geldi"),
        put(2, "", &format!("rapor {filler}")),
        put(3, "", "rapor geldi"),
        put(4, "", "rapor rapor rapor geldi"),
        put(5, "rapor", "geldi"),
        put(6, "", "karaporlar"),
        put(7, "", "baska"),
    ])
    .unwrap();
    assert_eq!(search(&db, "rapor", Match::Word, 9), [5, 4, 3, 2]);
    assert_eq!(search(&db, "rapor", Match::Prefix, 9), [5, 4, 3, 2, 1]);
    assert_eq!(search(&db, "rapor", Match::Substring, 9)[..4], [5, 4, 3, 2]);
    assert_eq!(search(&db, "RAPOR", Match::Prefix, 2), [5, 4]);
    // The rarer term decides.
    db.commit(vec![
        put(8, "", "geldi nadir nadir nadir"),
        put(9, "", "geldi geldi geldi nadir"),
    ])
    .unwrap();
    assert_eq!(search(&db, "geldi nadir", Match::Word, 9), [8, 9]);
}

const WORDS: [&str; 12] = [
    "ve", "veri", "verim", "bir", "biri", "kar", "kartal", "rapor", "raporlar", "ab", "abc", "z",
];
const TERMS: [&str; 9] = [
    "ve",
    "bir",
    "ve bir",
    "kar ab",
    "ver",
    "ve bir rapor",
    "a k",
    "ve bir kar rapor ab",
    "z zz",
];

/// The rule: per term, the count in eight steps against the length, twice the
/// weight in a title; parts of a word at 0.3 and only without the whole word.
fn score(title: &[&str], text: &[&str], term: &str, prefix: bool) -> (f64, f64) {
    let steps = [1.0, 2.0, 3.0, 4.5, 7.0, 11.5, 20.0, 40.0];
    let last = [1, 2, 3, 5, 8, 14, 25, usize::MAX];
    let mut length = title.len() + text.len();
    // Three bits after the first are kept of a length.
    let drop = length.checked_ilog2().unwrap_or(0).saturating_sub(3);
    length = length >> drop << drop;
    let of = |word: &str| {
        let count = |words: &[&str]| words.iter().filter(|w| **w == word).count();
        let all = count(title) + count(text);
        if all == 0 {
            return 0.0;
        }
        let n: f64 = steps[last.iter().position(|&l| all <= l).unwrap()];
        let mut s = n / (n + 1.2 * (0.25 + 0.75 * length as f64 / 400.0));
        if count(title) > 0 {
            s += 2.0 / (1.0 + 1.2 * (0.25 + 0.75 * title.len() as f64 / 3.0));
        }
        s
    };
    let part = |w: &&str| prefix && w.len() > term.len() && w.starts_with(term);
    let parts = WORDS.iter().copied().filter(part).map(of);
    (of(term), parts.fold(0.0, f64::max))
}

#[test]
fn every_page_follows_the_written_rule() {
    let t = Temp::new("rule");
    let mut db = Database::open(&t.0).unwrap();
    let mut seed = 5u64;
    let mut next = |below: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below
    };
    let documents: Vec<[Vec<&str>; 2]> = (0..2500)
        .map(|_| {
            let mut words = |n: usize| -> Vec<&str> {
                let word = |_| WORDS[next(WORDS.len()).min(next(WORDS.len()))];
                (0..n).map(word).collect()
            };
            let title_words = [0, 0, 1, 4][words(1)[0].len() % 4];
            let title = words(title_words);
            let n = words(3).concat().len();
            [title, words(n * n / 3)]
        })
        .collect();
    let batch = documents.iter().enumerate();
    db.commit(
        batch
            .map(|(id, [title, text])| put(id, &title.join(" "), &text.join(" ")))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    for text in TERMS {
        for matching in [Match::Prefix, Match::Word] {
            let terms: Vec<&str> = text.split(' ').collect();
            let scores: Vec<Vec<(f64, f64)>> = (documents.iter())
                .map(|[title, body]| {
                    let one = |t: &&str| score(title, body, t, matching == Match::Prefix);
                    terms.iter().map(one).collect()
                })
                .collect();
            let all = documents.len() as f64;
            let weights: Vec<Option<f64>> = (0..terms.len())
                .map(|t| {
                    let n = scores.iter().filter(|s| s[t].0 > 0.0).count() as f64;
                    // Without the whole word its weight is an estimate.
                    (n > 0.0).then(|| (1.0 + (all - n + 0.5) / (n + 0.5)).ln())
                })
                .collect();
            if terms.len() > 1 && weights.iter().any(Option::is_none) {
                continue;
            }
            let total = |id: usize| -> f64 {
                let each = scores[id].iter().zip(&weights);
                each.map(|(s, w)| w.unwrap_or(1.0) * if s.0 > 0.0 { s.0 } else { 0.3 * s.1 })
                    .sum()
            };
            let holds = |id: &usize| scores[*id].iter().all(|s| s.0 + s.1 > 0.0);
            let mut want: Vec<usize> = (0..documents.len()).filter(holds).collect();
            want.sort_by(|a, b| total(*b).total_cmp(&total(*a)).then(a.cmp(b)));
            for limit in [1, 10, 100, 1000] {
                let got = search(&db, text, matching, limit);
                let context = format!("{text:?} {matching:?} {limit}");
                assert_eq!(got.len(), want.len().min(limit), "{context}");
                for (got, want) in got.iter().zip(&want) {
                    // Integer points round: only close scores may differ.
                    let (a, b) = (total(*got), total(*want));
                    assert!((a - b).abs() < 1e-4, "{context}: {got} {a}, {want} {b}");
                }
            }
        }
    }
    let q = Query {
        text: "ve".into(),
        limit: 10,
        sort: Sort::Relevance,
        ..Query::new("shared")
    };
    assert_eq!(db.search(&q).unwrap().total, MatchTotal::AtLeast(10));
}
