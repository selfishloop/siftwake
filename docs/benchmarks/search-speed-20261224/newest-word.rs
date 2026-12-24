use siftwake::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let db = Database::open(&a[1]).unwrap();
    let secs: f64 = a[2].parse().unwrap();
    for term in &a[3..] {
        let mut q = Query::new("shared");
        q.text = term.clone(); q.matching = Match::Word; q.hits = Hits::Keys; q.limit = 50;
        q.sort = Sort::field("mtime", SortOrder::Desc);
        let mut v = vec![]; let s = std::time::Instant::now(); let mut n = 0;
        while s.elapsed().as_secs_f64() < secs { let t = std::time::Instant::now(); n = db.search(&q).unwrap().hits.len(); v.push(t.elapsed().as_secs_f64() * 1e3); }
        v.sort_by(f64::total_cmp);
        println!("{term} hits {n} p50 {:.3} p95 {:.3}", v[v.len() / 2], v[v.len() * 95 / 100]);
    }
}
