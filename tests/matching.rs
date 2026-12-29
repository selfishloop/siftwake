//! `Match::Word`, `Match::Prefix` and `Match::Substring` against an
//! independent model on every path (delta, runs with and without the word
//! dictionary, merge, snapshot; first page, exact count, field order), and
//! `Hits::Keys` returning the same keys and versions as `Hits::Full` without
//! reading documents.
use siftwake::{Count, Database, Document, Guard, Hits, Key, Match, Mutation, Options, Query};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "siftwake-matching-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The model's own folding: lowercase with the Turkish letters mapped.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| {
            match c {
                'I' | 'İ' | 'ı' => 'i',
                'Ç' | 'ç' => 'c',
                'Ğ' | 'ğ' => 'g',
                'Ö' | 'ö' => 'o',
                'Ş' | 'ş' => 's',
                'Ü' | 'ü' => 'u',
                _ => c,
            }
            .to_lowercase()
        })
        .collect()
}

/// Words of folded text: maximal runs of letters and digits.
fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The model of one term in one document. A term of letters and digits is
/// checked against the words; a term with other characters must occur in the
/// text with a word boundary at each end that is a letter or digit (start for
/// `Prefix`, both for `Word`).
fn term_matches(title: &str, text: &str, term: &str, mode: Match) -> bool {
    [title, text].iter().any(|field| {
        let folded = fold(field);
        if mode == Match::Substring {
            return folded.contains(term);
        }
        if term.chars().all(char::is_alphanumeric) {
            return match mode {
                Match::Prefix => words(&folded).iter().any(|w| w.starts_with(term)),
                _ => words(&folded).iter().any(|w| w == term),
            };
        }
        let chars: Vec<char> = folded.chars().collect();
        let t: Vec<char> = term.chars().collect();
        let alnum = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric());
        (0..=chars.len().saturating_sub(t.len())).any(|at| {
            chars.len() >= t.len()
                && chars[at..at + t.len()] == t[..]
                && (!t[0].is_alphanumeric() || at == 0 || !alnum(chars.get(at - 1)))
                && (mode != Match::Word
                    || !t[t.len() - 1].is_alphanumeric()
                    || !alnum(chars.get(at + t.len())))
        })
    })
}

const WORDS: &[&str] = &[
    "Kartal",
    "kartalın",
    "(kartal)",
    "kartallar,",
    "Ankara'nın",
    "ANKARA",
    "kitaplarımızdan",
    "kitap.",
    "rapor2024",
    "2024",
    "Şirket",
    "şirketin",
    "ve",
    "veri",
    "(ve",
    "tal",
    "İstanbul",
    "istanbul'da",
    "zeytin;",
    "limon",
    "pusula",
    "ışık",
    "Işık",
    "x-ve",
    "“if”",
    "tarif",
    "ifade",
    "10.0.0",
    "ax-x-x",
];
const QUERIES: &[&str] = &[
    "kartal",
    "kar",
    "ankara",
    "ankaranin",
    "kitap",
    "rapor",
    "2024",
    "sirket",
    "ve",
    "tal",
    "istanbul",
    "isik",
    "if",
    "ka",
    "kartal ankara",
    "kitap 2024",
    "zeytin limon",
    "yok",
    // Terms with punctuation, and punctuation only.
    "ankara'nin",
    "(kartal)",
    "x-ve",
    "kitap.",
    "istanbul'da",
    "zeytin;",
    // Their later occurrences in "10.0.0" and "ax-x-x" overlap the first.
    "0.0",
    "x-x",
    "'",
    "-",
    "kartal) ankara",
];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// id -> (title, text, mtime)
type Model = BTreeMap<String, (String, String, i64)>;

fn write(db: &mut Database, model: &mut Model, rng: &mut Rng, count: usize) {
    let mut batch = BTreeMap::new();
    for _ in 0..count {
        let id = format!("{:03}", rng.next() % 200);
        let pick = |rng: &mut Rng, n: u64| {
            (0..1 + rng.next() % n)
                .map(|_| WORDS[(rng.next() % WORDS.len() as u64) as usize])
                .collect::<Vec<_>>()
                .join(" ")
        };
        let title = pick(rng, 2);
        let text = pick(rng, 6);
        batch.insert(id, (title, text, (rng.next() % 1000) as i64));
    }
    let mut mutations = Vec::new();
    for (id, (title, text, mtime)) in batch {
        mutations.push(Mutation::Put {
            document: Document {
                key: Key::new("shared", "m", &id),
                title: title.clone(),
                text: text.clone(),
                fields: BTreeMap::from([("mtime".into(), mtime.into())]),
                links: vec![],
            },
            guard: Guard::Any,
        });
        model.insert(id, (title, text, mtime));
    }
    db.commit(mutations).unwrap();
}

fn expected(model: &Model, text: &str, mode: Match) -> Vec<String> {
    let terms: Vec<String> = text.split_whitespace().map(fold).collect();
    model
        .iter()
        .filter(|(_, (title, body, _))| terms.iter().all(|t| term_matches(title, body, t, mode)))
        .map(|(id, _)| id.clone())
        .collect()
}

fn query(text: &str, mode: Match) -> Query {
    let mut q = Query::new("shared");
    q.collection = Some("m".into());
    q.text = text.into();
    q.matching = mode;
    q.limit = 200;
    q
}

fn ids(page: &siftwake::Page) -> Vec<String> {
    page.hits.iter().map(|h| h.key.id.clone()).collect()
}

fn check(db: &mut Database, model: &Model, label: &str) {
    let reader = db.snapshot_reader().unwrap();
    let snapshot = reader.acquire().unwrap();
    for mode in [Match::Word, Match::Prefix, Match::Substring] {
        for text in QUERIES {
            let want = expected(model, text, mode);
            let tag = format!("{label}: {mode:?} {text:?}");
            for count in [Count::Fast, Count::Exact] {
                let mut q = query(text, mode);
                q.count = count;
                let full = db.search(&q).unwrap();
                assert_eq!(ids(&full), want, "{tag} {count:?}");
                assert_eq!(full.total.count(), want.len(), "{tag} {count:?}");
                q.hits = Hits::Keys;
                let keys = db.search(&q).unwrap();
                assert_eq!(ids(&keys), want, "{tag} {count:?} keys");
                for (k, f) in keys.hits.iter().zip(&full.hits) {
                    assert_eq!((&k.key, k.version), (&f.key, f.version), "{tag}");
                    assert!(k.document.is_none() && f.document.is_some(), "{tag}");
                }
                assert_eq!(ids(&snapshot.search(&q).unwrap()), want, "{tag} snapshot");
            }
            // Newest first.
            {
                let mut ranked: Vec<(i64, String)> =
                    want.iter().map(|id| (-model[id].2, id.clone())).collect();
                ranked.sort();
                let mut q = query(text, mode);
                q.sort = siftwake::Sort::field("mtime", siftwake::SortOrder::Desc);
                let got = db.search(&q).unwrap();
                assert_eq!(
                    ids(&got),
                    ranked.into_iter().map(|(_, id)| id).collect::<Vec<_>>(),
                    "{tag} sorted"
                );
            }
        }
    }
}

#[test]
fn every_mode_matches_the_model_on_every_path() {
    for dictionary in [true, false] {
        let t = Temp::new();
        let options = || Options {
            derived_indexes: dictionary,
            ..Options::default()
        };
        let mut db = Database::open_with_options(&t.0, options()).unwrap();
        let mut model = Model::new();
        let mut rng = Rng(0xfeed_5eed ^ dictionary as u64);
        write(&mut db, &mut model, &mut rng, 60);
        check(&mut db, &model, &format!("delta dict={dictionary}"));
        for _ in 0..2 {
            write(&mut db, &mut model, &mut rng, 80);
            db.flush().unwrap();
        }
        write(&mut db, &mut model, &mut rng, 20);
        check(&mut db, &model, &format!("runs + delta dict={dictionary}"));
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        check(&mut db, &model, &format!("merged dict={dictionary}"));
        drop(db);
        let mut db = Database::open_with_options(&t.0, options()).unwrap();
        check(&mut db, &model, &format!("reopened dict={dictionary}"));
    }
}

#[test]
fn the_default_is_prefix_matching_and_full_hits() {
    let q = Query::new("shared");
    assert_eq!((q.matching, q.hits), (Match::Prefix, Hits::Full));
    let q: Query =
        serde_json::from_str(r#"{"scope":"shared","matching":"word","hits":"keys"}"#).unwrap();
    assert_eq!((q.matching, q.hits), (Match::Word, Hits::Keys));
}

#[test]
fn boundaries_follow_letters_and_digits() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    let doc = |id: &str, text: &str| Mutation::Put {
        document: Document {
            key: Key::new("shared", "m", id),
            title: String::new(),
            text: text.into(),
            fields: BTreeMap::new(),
            links: vec![],
        },
        guard: Guard::Any,
    };
    db.commit([
        doc("a", "Ankara'nın merkezi"),
        doc("b", "(kartal) uçtu"),
        doc("c", "rapor2024.pdf"),
        doc("d", "kartallar"),
    ])
    .unwrap();
    let find =
        |text: &str, mode: Match| -> Vec<String> { ids(&db.search(&query(text, mode)).unwrap()) };
    assert_eq!(
        find("ankara", Match::Word),
        ["a"],
        "an apostrophe ends a word"
    );
    assert_eq!(
        find("kartal", Match::Word),
        ["b"],
        "parentheses are boundaries"
    );
    assert_eq!(find("kartal", Match::Prefix), ["b", "d"]);
    assert!(find("2024", Match::Prefix).is_empty(), "inside rapor2024");
    assert_eq!(find("2024", Match::Substring), ["c"]);
    assert_eq!(
        find("rapor2024", Match::Word),
        ["c"],
        "the dot is a boundary"
    );
    assert_eq!(
        find("ankara'nın", Match::Word),
        ["a"],
        "a term may hold an apostrophe"
    );
}

/// With `Hits::Keys` and a term the word dictionary answers, no document is
/// read: a damaged document payload in a run is not noticed, while
/// `Hits::Full` leaves the document out and says so.
#[test]
fn keys_only_hits_do_not_read_documents() {
    let t = Temp::new();
    let mut db = Database::open(&t.0).unwrap();
    let body = format!("ozelkelime {}", "dolgu ".repeat(20_000));
    db.commit([Mutation::Put {
        document: Document {
            key: Key::new("shared", "m", "big"),
            title: String::new(),
            text: body,
            fields: BTreeMap::new(),
            links: vec![],
        },
        guard: Guard::Any,
    }])
    .unwrap();
    db.maintain_idle().unwrap();
    db.wait_for_derived_indexes().unwrap();
    drop(db);
    let run = fs::read_dir(&t.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.to_str().unwrap().contains("run-") && p.extension().is_some_and(|x| x == "swdb")
        })
        .max()
        .unwrap();
    let mut bytes = fs::read(&run).unwrap();
    let at = bytes.len() / 2;
    bytes[at] ^= 0x20;
    fs::write(&run, &bytes).unwrap();
    let db = Database::open(&t.0).unwrap();
    let mut q = query("ozelkelime", Match::Prefix);
    q.hits = Hits::Keys;
    let page = db.search(&q).unwrap();
    assert_eq!(ids(&page), ["big"]);
    q.hits = Hits::Full;
    // The full hit reads the damaged payload: left out, here and later.
    for hits in [Hits::Full, Hits::Keys] {
        q.hits = hits;
        let page = db.search(&q).unwrap();
        assert_eq!((page.hits.len(), page.damaged_skipped), (0, 1));
    }
}

/// Long texts are checked in folded blocks: occurrences placed around the
/// block boundaries are judged with both neighbours, on runs without the
/// word dictionary (where every candidate is verified).
#[test]
fn block_boundaries_do_not_change_word_and_prefix_results() {
    let t = Temp::new();
    let options = || Options {
        derived_indexes: false,
        ..Options::default()
    };
    let mut db = Database::open_with_options(&t.0, options()).unwrap();
    let mut model = Model::new();
    let mut mutations = Vec::new();
    let variants = [
        "kartal",
        "akartal",
        "kartalx",
        "(kartal)",
        "kartal'ın",
        "xkartalx",
    ];
    let mut n = 0;
    for boundary in [4096usize, 8192] {
        for shift in 0..12usize {
            for variant in variants {
                // The variant starts `shift` bytes before the boundary.
                let pad = boundary.saturating_sub(shift);
                let mut text = "b".repeat(pad.saturating_sub(1));
                text.push(' ');
                text.push_str(variant);
                text.push_str(" son");
                text.push_str(&" dolgu".repeat(200));
                let id = format!("{n:04}");
                n += 1;
                mutations.push(Mutation::Put {
                    document: Document {
                        key: Key::new("shared", "m", &id),
                        title: String::new(),
                        text: text.clone(),
                        fields: BTreeMap::from([("mtime".into(), 0.into())]),
                        links: vec![],
                    },
                    guard: Guard::Any,
                });
                model.insert(id, (String::new(), text, 0));
            }
        }
    }
    for chunk in mutations.chunks(100) {
        db.commit(chunk.to_vec()).unwrap();
    }
    db.flush().unwrap();
    for mode in [Match::Word, Match::Prefix, Match::Substring] {
        for text in ["kartal", "kartalx", "son kartal"] {
            let mut q = query(text, mode);
            q.count = Count::Exact;
            q.limit = 1000;
            assert_eq!(
                ids(&db.search(&q).unwrap()),
                expected(&model, text, mode),
                "{mode:?} {text:?}"
            );
        }
    }
}
