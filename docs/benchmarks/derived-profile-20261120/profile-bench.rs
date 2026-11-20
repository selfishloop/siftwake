//! Derived cache build profile on an existing slot. Writes only derived files.
use serde_json::json;
use siftwake::Database;
use std::time::Instant;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() -> Result<()> {
    let dir = std::env::args().nth(1).expect("slot");
    let t = Instant::now();
    let mut db = Database::open(&dir)?;
    let open_ms = ms(t);
    let t = Instant::now();
    let order = db.prepare_order_indexes()?;
    let order_ms = ms(t);
    let t = Instant::now();
    let words = db.prepare_word_indexes()?;
    let words_ms = ms(t);
    drop(db);
    let t = Instant::now();
    let db = Database::open(&dir)?;
    let reopen_ms = ms(t);
    let p = words.built.phase_us;
    println!(
        "{}",
        json!({"open_ms":open_ms,"reopen_with_caches_ms":reopen_ms,"order_ms":order_ms,
            "order_runs":order.runs,"order_bytes":order.bytes,"words_ms":words_ms,
            "word_runs":words.runs,"documents":words.built.documents,"tokens":words.built.tokens,
            "word_postings":words.built.word_postings,"gram_postings":words.built.gram_postings,
            "word_bytes":words.built.bytes,
            "phase_ms":{"read_decode":p[0] as f64/1e3,"fold_tokenize_spill":p[1] as f64/1e3,
                "token_merge_records":p[2] as f64/1e3,"gram_merge_directory":p[3] as f64/1e3,
                "assemble":p[4] as f64/1e3},
            "attached_words":db.word_index_bytes(),"attached_order":db.order_index_bytes()})
    );
    Ok(())
}
