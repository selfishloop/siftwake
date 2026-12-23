use siftwake::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let db = Database::open(&a[1]).unwrap();
    for text in &a[2..] {
        let mut q = Query::new("shared");
        q.text = text.clone(); q.matching = Match::Substring; q.hits = Hits::Keys;
        let mut t = vec![]; let mut last = 0;
        for _ in 0..40 { let s = std::time::Instant::now(); last = db.search(&q).unwrap().hits.len(); t.push(s.elapsed().as_secs_f64()*1e3); }
        t.sort_by(f64::total_cmp);
        print!("{text}:{:.2}({last}) ", t[20]);
    }
    println!();
}
