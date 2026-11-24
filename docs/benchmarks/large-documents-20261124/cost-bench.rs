//! large-bench cost: builder bytes and process memory for documents of
//! 256 KiB .. 32 MiB built from consecutive corpus bodies, in memory only.
#[allow(dead_code)]
#[path = "C:/Users/Serkan/Documents/ChatGPT/fdb/tools/bench_support/churn.rs"]
mod churn;

use churn::{Corpus, Result, Row, emit, memory, start_memory_sampler};
use serde_json::json;
use std::time::Instant;

fn private() -> f64 {
    memory()["private_bytes"].as_u64().unwrap_or(0) as f64 / 1048576.0
}

fn main() -> Result<()> {
    let mut corpus = Corpus::open()?;
    start_memory_sampler();
    let mut next = 0usize;
    for mib in [0.25f64, 2.0, 8.0, 32.0] {
        let target = (mib * 1048576.0) as usize - 4096;
        let mut text = String::with_capacity(target + 1);
        let first = next;
        while text.len() < target {
            let d = corpus.document(next % 50_000, &Row { body: next % 50_000, revision: 0, version: 0 })?;
            next += 1;
            for c in d.text.chars() {
                if text.len() + c.len_utf8() > target { break; }
                text.push(c);
            }
            text.push(' ');
        }
        let mut doc = corpus.document(first, &Row { body: first, revision: 0, version: 0 })?;
        doc.text = text;
        let before = private();
        let t = Instant::now();
        let cost = siftwake::diag::builder_cost(&doc)?;
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        emit(json!({"mib":mib,"text_bytes":doc.text.len(),"bodies":next-first,
            "builder_cost_mib":cost as f64/1048576.0,"build_ms":ms,
            "private_before_mib":before,"private_after_mib":private(),
            "peak_private_mib":memory()["os_lifetime_peak_private_commit_bytes"].as_u64().unwrap_or(0) as f64/1048576.0}));
    }
    Ok(())
}
