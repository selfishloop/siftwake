use siftwake::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let db = Database::open(&a[1]).unwrap();
    for (mode, m) in [("prefix", Match::Prefix), ("sub", Match::Substring), ("word", Match::Word)] {
        for (order, sort) in [("key", Sort::Key), ("new", Sort::field("mtime", SortOrder::Desc))] {
            let mut line = format!("{mode}/{order}: ");
            for term in a[2].split(',') {
                let mut q = Query::new("s");
                q.text = term.into(); q.matching = m; q.hits = Hits::Keys; q.limit = 50; q.sort = sort.clone();
                let mut v = vec![]; let s = std::time::Instant::now(); let mut h = 0u64;
                while v.len() < 9 || (v.len() < 101 && s.elapsed().as_secs_f64() < 0.4) { let t = std::time::Instant::now(); let p = db.search(&q).unwrap(); v.push(t.elapsed().as_secs_f64() * 1e3);
                    h = p.hits.iter().flat_map(|h| h.key.id.bytes()).fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64)); }
                v.sort_by(f64::total_cmp);
                line += &format!("{term} {:.3} #{:03x} | ", v[v.len() / 2], h & 0xfff);
            }
            println!("{line}");
        }
    }
}
