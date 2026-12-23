use siftwake::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let db = Database::open(&a[1]).unwrap();
    let n: usize = a[2].parse().unwrap();
    let only = a.get(3).cloned();
    for (text, m) in [("apor", Match::Substring), ("k1f3", Match::Substring), ("yokk", Match::Substring), ("ist", Match::Prefix), ("rapor", Match::Word)] {
        if only.as_deref().is_some_and(|o| o != text) { continue; }
        let mut q = Query::new("shared");
        q.text = text.into(); q.matching = m; q.hits = Hits::Keys;
        let mut t = vec![]; let mut last = String::new();
        for _ in 0..n { let s = std::time::Instant::now(); let p = db.search(&q).unwrap(); t.push(s.elapsed().as_secs_f64()*1e3); last = format!("{} {:?}", p.hits.len(), p.total); }
        let first = t[0]; t.sort_by(f64::total_cmp);
        println!("{text:6} first {first:.2} p50 {:.3} p95 {:.3} {last}", t[n/2], t[n*95/100]);
    }
}
