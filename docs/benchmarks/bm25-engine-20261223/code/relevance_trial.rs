// Trial oracle: scores from the documents themselves.
use siftwake::*;
use std::collections::HashMap;
fn value(c: u32) -> f32 {
    match c { 0 => 0.0, 1 => 1.0, 2 => 2.0, 3 => 3.0, 4 | 5 => 4.5, 6..=8 => 7.0, 9..=14 => 11.5, 15..=25 => 20.0, _ => 40.0 }
}
fn length(l: u32) -> u32 {
    if l < 8 { return l }
    let s = 31 - l.leading_zeros() - 3;
    l >> s << s
}
#[test]
fn best_pages_match_the_documents() {
    let dir = std::env::temp_dir().join(format!("siftwake-relevance-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut db = Database::open(&dir).unwrap();
    let mut seed = 7u64;
    let mut next = move |n: u64| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed % n };
    let vocabulary: Vec<String> = (0..400).map(|n| ["ka", "kar", "ve", "veri", "bir", "ol", "m", "tar"][n % 8].to_string() + &if n < 8 { String::new() } else { format!("{}", (b'a' + (n / 8 % 26) as u8) as char).repeat(1 + n % 3) + &(n / 40).to_string() }).collect();
    let mut live: HashMap<u64, (String, String)> = HashMap::new();
    for round in 0..14 {
        let mut batch = vec![];
        let mut used = std::collections::HashSet::new();
        for _ in 0..300 {
            let id = next(2500);
            if !used.insert(id) { continue }
            let mut words = vec![];
            let long = next(9) == 0;
            for _ in 0..1 + next(if long { 900 } else { 60 }) {
                let r = next(400) * next(400) / 400;
                words.push(vocabulary[(r * next(400) / 400) as usize].clone());
            }
            let title = vocabulary[next(400) as usize].clone();
            let text = words.join(" ");
            live.insert(id, (title.clone(), text.clone()));
            batch.push(Mutation::Put { document: Document { key: Key::new("s", "c", &id.to_string()), title, text, fields: Default::default(), links: Default::default() }, guard: Guard::Any });
        }
        db.commit(batch.into_iter().map(Ok)).unwrap();
        if round == 9 { db.maintain_idle().unwrap(); }
        if round == 5 || round == 9 || round == 13 { check(&db, &live); }
    }
    db.maintain_idle().unwrap();
    check(&db, &live);
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}
fn check(db: &Database, live: &HashMap<u64, (String, String)>) {
    for q in ["ve", "ka", "kar", "ol", "k", "v", "tara", "mb", "zz", "ve bir", "kar ol", "ve karc", "tarb olc", "k v", "veri m"] {
        for k in [10, 50] {
            let (a, work) = db.trial_relevance_ids(q, k, true).unwrap();
            let (b, all) = db.trial_relevance_ids(q, k, false).unwrap();
            assert_eq!(a.len(), b.len(), "{q}");
            for (x, y) in a.iter().zip(&b) { assert!((x.0 - y.0).abs() < 1e-5, "{q} {k} {x:?} {y:?}"); }
            assert!(work.records <= all.records * 2);
        }
        // Without the rarity weight one term is compared exactly.
        if q.contains(' ') { 
            let page = db.trial_relevance(q, 50).unwrap();
            let n = live.values().filter(|(t, x)| q.split(' ').all(|w| t.split(' ').chain(x.split(' ')).any(|v| v.starts_with(w)))).count();
            assert_eq!(page.len(), n.min(50), "{q}");
            continue;
        }
        let mut want: Vec<f32> = live.values().filter_map(|(title, text)| {
            let len = 1 + text.split(' ').count() as u32;
            let norm = 1.2 * (0.25 + 0.75 * length(len) as f32 / 400.0);
            let mut counts: HashMap<&str, (u32, bool)> = HashMap::new();
            counts.entry(title).or_default().1 = true;
            for w in std::iter::once(title.as_str()).chain(text.split(' ')) { counts.entry(w).or_default().0 += 1; }
            counts.iter().filter(|(w, _)| w.starts_with(q)).map(|(w, (c, t))| {
                let v = value(*c);
                (v / (v + norm) + if *t { 2.0 / (1.0 + 1.2 * 0.5) } else { 0.0 }) * if *w == q { 1.0 } else { 0.3 }
            }).reduce(f32::max)
        }).collect();
        want.sort_by(|a, b| b.total_cmp(a));
        let page = db.trial_relevance(q, 50).unwrap();
        assert_eq!(page.len(), want.len().min(50), "{q}");
        if page.is_empty() { continue }
        let weight = page[0].0 / want[0];
        for ((s, _), w) in page.iter().zip(&want) { assert!((s / weight - w).abs() < 1e-4, "{q}: {} {w}", s / weight); }
    }
}
