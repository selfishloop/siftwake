// relq <sift|tan> <dir> <mode> <keys|docs> <k> <seconds or rounds> <query, @file or %file>
// sift: as maintenance leaves it; sift0: without its large merges
// relq load <sift|sift0|sift1|tan|tan1>   (1: merged into one) <dir> <documents> <corpus> [passage bytes]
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
// Every query of the file in turn, again and again: no query follows itself.
fn mix(file: &str, rounds: usize, mut f: impl FnMut(&str) -> R<usize>) -> R<()> {
    let all = std::fs::read_to_string(file)?;
    let qs: Vec<&str> = all.lines().map(|l| l.split('\t').nth(1).unwrap()).collect();
    let mut t = vec![vec![]; qs.len()]; let mut n = vec![0; qs.len()];
    for r in 0..=rounds { for (i, q) in qs.iter().enumerate() { let s = Instant::now(); n[i] = f(q)?; if r > 0 { t[i].push(s.elapsed().as_nanos() as f64 / 1e3); } } }
    for (i, q) in qs.iter().enumerate() { t[i].sort_by(f64::total_cmp); println!("{q}\t{:.1}\t{}", t[i][t[i].len() / 2], n[i]); }
    Ok(())
}
fn fold(t: &str) -> String {
    t.chars().flat_map(|c| match c { 'I' | 'İ' | 'ı' => 'i', 'Ç' | 'ç' => 'c', 'Ğ' | 'ğ' => 'g', 'Ö' | 'ö' => 'o', 'Ş' | 'ş' => 's', 'Ü' | 'ü' => 'u', _ => c }.to_lowercase()).collect()
}
// The real documents in order; with a passage size, each cut between words into
// passages of at least that many bytes, every one with the title of its document.
fn corpus(path: &str, n: usize, size: usize, mut put: impl FnMut(String, String) -> R<()>) -> R<usize> {
    use std::io::Read;
    let mut f = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(path)?);
    f.read_exact(&mut [0u8; 20])?;
    let mut done = 0;
    while done < n {
        let mut h = [0u8; 16];
        if f.read_exact(&mut h).is_err() { break; }
        let mut b = vec![0; u32::from_le_bytes(h[..4].try_into()?) as usize];
        f.read_exact(&mut b)?;
        let j: serde_json::Value = serde_json::from_slice(&b)?;
        let d = &j["document"];
        let (title, text) = (d["title"].as_str().unwrap(), d["text"].as_str().unwrap());
        if size == 0 { put(title.into(), text.into())?; done += 1; continue; }
        let mut part = String::new();
        for w in text.split_inclusive(char::is_whitespace) {
            part.push_str(w);
            if part.len() >= size { put(title.into(), std::mem::take(&mut part))?; done += 1; if done == n { break; } }
        }
        if done < n && part.len() > 40 { put(title.into(), part)?; done += 1; }
    }
    Ok(done)
}
fn load(a: &[String]) -> R<()> {
    let (engine, dir, n, path, size) = (&a[1], std::path::Path::new(&a[2]), a[3].parse()?, &a[4], a.get(5).map_or(0, |x| x.parse().unwrap()));
    std::fs::create_dir_all(dir)?;
    assert!(std::fs::read_dir(dir)?.next().is_none(), "not empty");
    let t = Instant::now();
    let made = if engine.starts_with("sift") {
        let mut db = siftwake::Database::open_with_options(dir, siftwake::Options { large_merges: engine != "sift0", ..Default::default() })?;
        let mut took = vec![];
        let (mut batch, mut id) = (vec![], 0u64);
        let made = corpus(path, n, size, |title, text| {
            id += 1;
            batch.push(siftwake::Mutation::Put { document: siftwake::Document { key: siftwake::Key::new("s", "c", &format!("{id:08}")), title, text, fields: Default::default(), links: Default::default() }, guard: siftwake::Guard::Any });
            if batch.len() == 1000 { let c = Instant::now(); db.commit(std::mem::take(&mut batch).into_iter().map(Ok))?; took.push(c.elapsed().as_secs_f64() * 1e3); }
            Ok(())
        })?;
        if !batch.is_empty() { db.commit(batch.into_iter().map(Ok))?; }
        took.sort_by(f64::total_cmp);
        println!("commit of 1000: median {:.1} p99 {:.1} longest {:.0} ms", took[took.len() / 2], took[took.len() * 99 / 100], took[took.len() - 1]);
        let c = Instant::now();
        println!("{} files after {:.1} s of maintain_idle", db.maintain_idle()?.segments, c.elapsed().as_secs_f64());
        if engine == "sift1" { db.merge_all()?; db.maintain_idle()?; }
        made
    } else {
        use tantivy::{schema::*, *};
        let mut s = Schema::builder();
        let o = TextOptions::default().set_stored().set_indexing_options(TextFieldIndexing::default().set_tokenizer("raww").set_index_option(IndexRecordOption::WithFreqs));
        let (ti, tx) = (s.add_text_field("title", o.clone()), s.add_text_field("text", o));
        let ix = Index::create_in_dir(dir, s.build())?;
        ix.tokenizers().register("raww", tantivy::tokenizer::TextAnalyzer::builder(tantivy::tokenizer::SimpleTokenizer::default()).build());
        let mut w: IndexWriter = ix.writer_with_num_threads(1, 50_000_000)?;
        let mut k = 0;
        let made = corpus(path, n, size, |a, b| { w.add_document(doc!(ti => fold(&a), tx => fold(&b)))?; k += 1; if k % 1000 == 0 { w.commit()?; } Ok(()) })?;
        w.commit()?;
        w.wait_merging_threads()?;
        let mut w: IndexWriter = ix.writer_with_num_threads(1, 50_000_000)?;
        let ids = ix.searchable_segment_ids()?;
        if engine == "tan1" && ids.len() > 1 { w.merge(&ids).wait()?; }
        w.garbage_collect_files().wait()?;
        w.wait_merging_threads()?;
        made
    };
    let mb = std::fs::read_dir(dir)?.map(|f| f.unwrap().metadata().unwrap().len()).sum::<u64>() as f64 / 1e6;
    if let Ok(io) = std::fs::read_to_string("/proc/self/io") { println!("{}", io.lines().filter(|l| l.starts_with("write_bytes")).collect::<String>()); }
    println!("{engine} {made} documents {:.1} s {mb:.0} MB", t.elapsed().as_secs_f64());
    Ok(())
}
fn main() -> R<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "load" { return load(&a); }
    let (dir, docs, k, secs, q) = (&a[1], a[3] == "docs", a[4].parse::<usize>()?, a[5].parse::<f64>()?, a[6].as_str());
    if a[0] == "sift" {
        let db = siftwake::Database::open(dir)?;
        let mut x = siftwake::Query::new("s");
        x.text = q.into(); x.limit = k; x.sort = siftwake::Sort::Relevance;
        x.matching = match a[2].as_str() { "word" => siftwake::Match::Word, "substring" => siftwake::Match::Substring, _ => siftwake::Match::Prefix };
        if !docs { x.hits = siftwake::Hits::Keys; }
        if let Some(file) = q.strip_prefix('@') { return mix(file, secs as usize, |q| { x.text = q.into(); Ok(db.search(&x)?.hits.len()) }); }
        if let Some(file) = q.strip_prefix('%') { for l in std::fs::read_to_string(file)?.lines() { x.text = l.split('\t').nth(1).unwrap().into(); let p = db.search(&x)?; let k: Vec<_> = p.hits.iter().map(|h| h.key.id.as_str()).collect(); println!("{}\t{}", x.text, k.join(" ")); } return Ok(()); }
        return run(secs, || Ok(db.search(&x)?.hits.len()));
    }
    use tantivy::{collector::TopDocs, query::*, schema::*, *};
    let ix = Index::open_in_dir(dir)?; let s = ix.schema();
    let (ti, tx) = (s.get_field("title")?, s.get_field("text")?);
    let rd = ix.reader_builder().doc_store_cache_num_blocks(std::env::var("TCACHE").map_or(100, |n| n.parse().unwrap())).try_into()?.searcher();
    let both = a[2] != "text"; let pfx = a[2] == "pfx";
    let make = |q: &str| BooleanQuery::new(q.split(' ').map(|w| {
        let t = |f| Box::new(TermQuery::new(Term::from_field_text(f, w), IndexRecordOption::WithFreqs)) as Box<dyn Query>;
        (Occur::Must, if both { Box::new(BooleanQuery::new([(Occur::Should, Box::new(BoostQuery::new(t(ti), 2.0)) as Box<dyn Query>), (Occur::Should, t(tx))].into_iter().chain(pfx.then(|| [ti,tx].map(|f| (Occur::Should, Box::new(BoostQuery::new(Box::new(FuzzyTermQuery::new_prefix(Term::from_field_text(f,w),0,true)),0.3)) as Box<dyn Query>))).into_iter().flatten()).collect())) as Box<dyn Query> } else { t(tx) })
    }).collect());
    if let Some(file) = q.strip_prefix('@') { return mix(file, secs as usize, |q| { let v = rd.search(&make(q), &TopDocs::with_limit(k).order_by_score())?; if docs { for (_, d) in &v { let _: TantivyDocument = rd.doc(*d)?; } } Ok(v.len()) }); }
    let b = make(q);
    println!("segments {}", rd.segment_readers().len());
    run(secs, || { let v = rd.search(&b, &TopDocs::with_limit(k).order_by_score())?; if docs { for (_, d) in &v { let _: TantivyDocument = rd.doc(*d)?; } } Ok(v.len()) })
}
