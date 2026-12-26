//! Search results against the reference model, in every storage state.
use crate::{Result, data::*, model::Model};
use serde_json::json;
use siftwake::*;
use std::{collections::BTreeMap, path::Path, time::Instant};

const FIXED: &[&str] = &[
    "ışık",
    "IŞIK",
    "isik",
    "İstanbul",
    "istanbul",
    "ISTANBUL",
    "İZMİR",
    "izmir",
    "satınalma",
    "SATINALMA",
    "olduğu",
    "OLDUĞU",
    "çalışıyor",
    "şğüöçıİ",
    "sguocii",
    "Ankara'nın",
    "'nın",
    "İstanbul'da",
    "s\u{327}ehir",
    "şehir",
    "i\u{307}stanbul",
    "gün",
    "u\u{308}ru\u{308}n",
    "é",
    "e\u{301}",
    "ẞ",
    "Straße",
    "STRASSE",
    "σίσυφοσ",
    "Σίσυφος",
    "東京",
    "京",
    "🦀",
    "ﬁnans",
    "x²",
    "Ⅷ",
    "ve",
    "a",
    "k",
    "x",
    "D:\\Projeler\\",
    ".pdf",
    "_00",
    "\\",
    "2026-12-0",
    "code=500",
    "worker-3",
    "\"ad\":\"",
    "\"etiket\":[",
    "tekrar tekrar",
    "aynı kelime",
    "yokboylekelime",
    "ve bir bu",
    "report error",
    "şirket invoice",
    "İstanbul olduğu çalışıyor",
    "ve yokboylekelime",
    "kitap",
    "kitaplar",
    "taplar",
    "lar",
    "ler",
    "%",
    "0.0",
    "0.0.0",
    "1.1",
    "0.10.0",
    "_",
    "*",
    "\"",
    "--",
    "\u{a0}",
    "—",
];

fn random_term(r: &mut Rng, d: &Document) -> String {
    let text = if r.below(6) == 0 { &d.title } else { &d.text };
    let words: Vec<&str> = text.split_whitespace().take(400).collect();
    if words.is_empty() {
        return "bos".into();
    }
    let w: Vec<char> = words[r.below(words.len())].chars().take(60).collect();
    let (from, len) = match r.below(4) {
        0 => (0, w.len()),
        1 => (0, 1 + r.below(w.len())),
        2 => {
            let f = r.below(w.len());
            (f, w.len() - f)
        }
        _ => {
            let f = r.below(w.len());
            (f, 1 + r.below(w.len() - f))
        }
    };
    let t: String = w[from..from + len].iter().collect();
    match r.below(4) {
        0 => t.to_uppercase(),
        _ => t,
    }
}

pub fn random_query(r: &mut Rng, docs: &[&Document]) -> Query {
    let pick = |r: &mut Rng| docs[r.below(docs.len())];
    let mut q = Query::new("shared");
    let terms = [1, 1, 1, 2, 2, 3, 0][r.below(7)];
    let same = pick(r);
    let t: Vec<_> = (0..terms)
        .map(|_| {
            let d = if r.below(3) == 0 { pick(r) } else { same };
            random_term(r, d)
        })
        .collect();
    q.text = t.join(" ");
    q.matching = [Match::Prefix, Match::Word, Match::Substring][r.below(3)];
    q.limit = [1, 10, 50, 200, 1000][r.below(5)];
    q.count = [Count::Fast, Count::Exact][r.below(2)];
    q.hits = [Hits::Full, Hits::Keys][r.below(2)];
    if r.below(4) == 0 {
        q.collection = Some(["files", "mail", "yok"][r.below(3)].into());
    }
    if r.below(4) == 0 {
        let f = ["kind", "owner", "archived", "day"][r.below(4)];
        q.exact.insert(f.into(), same.fields[f].clone());
    }
    if r.below(4) == 0 {
        let (field, top) = [("day", 30), ("size", 1 << 30)][r.below(2)];
        let min = r.below(top) as i64;
        q.ranges.push(Range {
            field: field.into(),
            min,
            max: min + r.below(top) as i64,
        });
    }
    match r.below(4) {
        0 => {
            let order = [SortOrder::Asc, SortOrder::Desc][r.below(2)];
            q.sort = Sort::field(["mtime", "size"][r.below(2)], order);
            q.count = Count::Fast;
            q.limit = q.limit.min(200);
        }
        1 => q.offset = r.below(3000),
        _ => {}
    }
    q
}

struct Tally {
    checked: BTreeMap<String, [u64; 3]>, // queries, with hits, wrong
    refused: BTreeMap<String, u64>,
    examples: Vec<String>,
}
impl Tally {
    fn query(&mut self, stage: &str, db: &Database, model: &Model, q: &Query) {
        let row = self
            .checked
            .entry(format!("{stage}/{:?}", q.matching))
            .or_default();
        match db.search(q) {
            Err(Error::Invalid(e)) => *self.refused.entry(e).or_default() += 1,
            Err(e) => {
                row[0] += 1;
                row[2] += 1;
                self.examples.push(format!("{stage}: error {e} for {q:?}"));
            }
            Ok(page) => {
                row[0] += 1;
                row[1] += u64::from(!page.hits.is_empty());
                if let Some(e) = model.compare(q, &page) {
                    row[2] += 1;
                    self.examples.push(format!("{stage}: {e} for {q:?}"));
                }
            }
        }
    }
    fn stage(&mut self, stage: &str, db: &Database, model: &Model, random: usize) -> Result<()> {
        let t = Instant::now();
        for text in FIXED {
            for matching in [Match::Prefix, Match::Word, Match::Substring] {
                let mut q = Query::new("shared");
                q.text = (*text).into();
                q.matching = matching;
                q.count = Count::Exact;
                self.query(stage, db, model, &q);
                q.count = Count::Fast;
                q.hits = Hits::Keys;
                self.query(stage, db, model, &q);
                q.sort = Sort::field("mtime", SortOrder::Desc);
                self.query(stage, db, model, &q);
            }
        }
        let docs: Vec<_> = model.0.values().map(|r| &r.document).collect();
        let mut r = Rng::new(99, stage.len() as u64);
        for _ in 0..random {
            self.query(stage, db, model, &random_query(&mut r, &docs));
        }
        // Pages of one query join to the full list, without gaps or repeats.
        for text in ["ve", "report", "lar", ""] {
            let mut q = Query::new("shared");
            q.text = text.into();
            q.matching = Match::Substring;
            q.hits = Hits::Keys;
            q.limit = 333;
            while q.offset + q.limit <= 4096 {
                self.query(stage, db, model, &q);
                q.offset += q.limit;
            }
        }
        // Every document, by key.
        for row in model.0.values() {
            match db.get(&row.document.key)? {
                Some(s) if s.version == row.version && s.document == row.document => {}
                _ => self
                    .examples
                    .push(format!("{stage}: get {} differs", row.document.key.id)),
            }
        }
        println!(
            "{}",
            json!({"stage": stage, "documents": model.0.len(), "seconds": t.elapsed().as_secs_f64(),
                "segments": db.stats()?.segments, "wrong_so_far": self.examples.len()})
        );
        Ok(())
    }
}

pub fn options() -> Options {
    Options {
        sorted_fields: vec!["mtime".into(), "size".into()],
        streamed_wal_layer: crate::light(),
        ..Options::default()
    }
}

pub fn run(dir: &str, n: usize) -> Result<()> {
    let dir = Path::new(dir);
    let _ = std::fs::remove_dir_all(dir);
    let mut tally = Tally {
        checked: BTreeMap::new(),
        refused: BTreeMap::new(),
        examples: vec![],
    };
    let mut model = Model::default();
    let mut db = Database::open_with_options(dir, options())?;
    let random = 600;
    // The light WAL layer takes commits of at most 128 changes; "changed" is
    // then queried with its delta still in memory.
    let size = if crate::light() { 40 } else { 500 };
    let put = |db: &mut Database, model: &mut Model, ids: Vec<usize>| -> Result<()> {
        for ids in ids.chunks(size) {
            let ver = db.stats()?.sequence + 1;
            let docs: Vec<_> = ids
                .iter()
                .map(|&i| document(i, ver, mixed_bytes(i, ver).min(65_536)))
                .collect();
            let seq = db.commit(docs.iter().map(|d| Mutation::Put {
                document: d.clone(),
                guard: Guard::Any,
            }))?;
            assert_eq!(seq, ver);
            docs.into_iter().for_each(|d| model.put(d, seq));
        }
        Ok(())
    };
    put(&mut db, &mut model, (0..n).collect())?;
    tally.stage("loaded", &db, &model, random)?;
    db.maintain_idle()?;
    db.wait_for_derived_indexes()?;
    tally.stage("maintained", &db, &model, random)?;
    let mut r = Rng::new(5, 5);
    let changed: std::collections::BTreeSet<_> = (0..n / 5).map(|_| r.below(n * 11 / 10)).collect();
    put(&mut db, &mut model, changed.into_iter().collect())?;
    let gone: Vec<Key> = model
        .0
        .keys()
        .filter(|_| r.below(10) == 0)
        .cloned()
        .collect();
    for part in gone.chunks(size) {
        db.commit(part.iter().map(|k| Mutation::Delete {
            key: k.clone(),
            guard: Guard::Any,
        }))?;
        part.iter().for_each(|k| drop(model.0.remove(k)));
    }
    tally.stage("changed", &db, &model, random)?;
    drop(db);
    let mut db = Database::open_with_options(dir, options())?;
    tally.stage("reopened", &db, &model, random)?;
    db.maintain_idle()?;
    db.wait_for_derived_indexes()?;
    tally.stage("changed-maintained", &db, &model, random)?;
    #[cfg(merge_all)]
    {
        db.merge_all()?;
        db.wait_for_derived_indexes()?;
        tally.stage("one-run", &db, &model, random)?;
    }
    let sound = db.check_now()?.is_sound();
    let wrong = tally.examples.len();
    tally.examples.truncate(20);
    println!(
        "{}",
        json!({"mode": "correct", "light_wal": crate::light(), "documents": n, "seed": SEED, "checked": tally.checked,
            "columns": ["queries", "with_hits", "wrong"], "refused": tally.refused,
            "examples": tally.examples, "wrong": wrong, "full_check_sound": sound,
            "status": if wrong == 0 && sound { "PASS" } else { "FAIL" }})
    );
    if wrong == 0 && sound {
        Ok(())
    } else {
        Err("wrong results".into())
    }
}
