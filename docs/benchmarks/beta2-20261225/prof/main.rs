// prof <sift|tan> <dir> <mode> <keys|docs> <k> <seconds> <query>
use std::time::Instant;
type R<T> = Result<T, Box<dyn std::error::Error>>;
fn run(secs: f64, mut f: impl FnMut() -> R<usize>) -> R<()> {
    for _ in 0..50 { f()?; }
    let (all, mut t, mut n) = (Instant::now(), vec![], 0);
    while all.elapsed().as_secs_f64() < secs { let s = Instant::now(); n = f()?; t.push(s.elapsed().as_nanos() as f64 / 1e3); }
    t.sort_by(f64::total_cmp);
    println!("{:.1} us  p90 {:.1}  hits {n}  runs {}", t[t.len() / 2], t[t.len() * 9 / 10], t.len());
    Ok(())
}
fn main() -> R<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (dir, docs, k, secs, q) = (&a[1], a[3] == "docs", a[4].parse::<usize>()?, a[5].parse::<f64>()?, a[6].as_str());
    if a[0] == "sift" {
        let db = siftwake::Database::open(dir)?;
        let mut x = siftwake::Query::new("s");
        x.text = q.into(); x.limit = k; x.sort = siftwake::Sort::Relevance;
        x.matching = match a[2].as_str() { "word" => siftwake::Match::Word, "substring" => siftwake::Match::Substring, _ => siftwake::Match::Prefix };
        if !docs { x.hits = siftwake::Hits::Keys; }
        return run(secs, || Ok(db.search(&x)?.hits.len()));
    }
    use tantivy::{collector::TopDocs, query::*, schema::*, *};
    let ix = Index::open_in_dir(dir)?; let s = ix.schema();
    let (ti, tx) = (s.get_field("title")?, s.get_field("text")?);
    let rd = ix.reader_builder().doc_store_cache_num_blocks(std::env::var("TCACHE").map_or(100, |n| n.parse().unwrap())).try_into()?.searcher();
    let both = a[2] != "text";
    let b = BooleanQuery::new(q.split(' ').map(|w| {
        let t = |f| Box::new(TermQuery::new(Term::from_field_text(f, w), IndexRecordOption::WithFreqs)) as Box<dyn Query>;
        (Occur::Must, if both { Box::new(BooleanQuery::new(vec![(Occur::Should, Box::new(BoostQuery::new(t(ti), 2.0)) as Box<dyn Query>), (Occur::Should, t(tx))])) as Box<dyn Query> } else { t(tx) })
    }).collect());
    println!("segments {}", rd.segment_readers().len());
    run(secs, || { let v = rd.search(&b, &TopDocs::with_limit(k).order_by_score())?; if docs { for (_, d) in &v { let _: TantivyDocument = rd.doc(*d)?; } } Ok(v.len()) })
}
