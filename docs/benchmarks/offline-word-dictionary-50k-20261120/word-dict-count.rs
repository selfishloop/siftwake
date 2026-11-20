//! Offline count: word-dictionary candidate path vs. document trigram path.
//! Reads the existing cap200k payload read-only. Creates no database.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::time::Instant;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
struct Stored {
    document: Doc,
}
#[derive(Deserialize)]
struct Doc {
    title: String,
    text: String,
}
#[derive(Deserialize)]
struct Case {
    text: String,
    base: usize,
}
#[derive(Deserialize)]
struct Entry {
    mask: u64,
}
#[derive(Deserialize)]
struct Catalog {
    entries: Vec<Entry>,
    cases: Vec<Case>,
}

/// Same mapping as the engine's `index::fold_into` (non-bounded variant;
/// the bounded variant only changes copying, not output).
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
            continue;
        }
        let mapped = match c {
            'İ' | 'ı' => 'i',
            'Ç' | 'ç' => 'c',
            'Ğ' | 'ğ' => 'g',
            'Ö' | 'ö' => 'o',
            'Ş' | 'ş' => 's',
            'Ü' | 'ü' => 'u',
            _ => c,
        };
        out.extend(mapped.to_lowercase());
    }
    out
}

/// Same windows as the engine's `index::grams`: char trigrams without whitespace.
fn grams_into(text: &str, set: &mut HashSet<[char; 3]>) {
    let mut chars = text.chars();
    let (Some(mut a), Some(mut b)) = (chars.next(), chars.next()) else {
        return;
    };
    for c in chars {
        if !a.is_whitespace() && !b.is_whitespace() && !c.is_whitespace() {
            set.insert([a, b, c]);
        }
        a = b;
        b = c;
    }
}

fn word(b: &[u8]) -> u32 {
    u32::from_le_bytes(b.try_into().unwrap())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let corpus_path = &args[1];
    let catalog_path = &args[2];
    let n: usize = args[3].parse()?;
    let started = Instant::now();

    let catalog: Catalog = serde_json::from_slice(&std::fs::read(catalog_path)?)?;
    assert_eq!(catalog.cases.len(), 41);
    let cases: Vec<(String, usize, Vec<String>)> = catalog
        .cases
        .iter()
        .map(|c| {
            (
                c.text.clone(),
                c.base,
                c.text.split_whitespace().map(fold).collect(),
            )
        })
        .collect();
    let case_grams: Vec<Vec<[char; 3]>> = cases
        .iter()
        .map(|(_, _, terms)| {
            let mut s = HashSet::new();
            for t in terms {
                grams_into(t, &mut s);
            }
            s.into_iter().collect()
        })
        .collect();

    let mut file = BufReader::with_capacity(1 << 20, File::open(corpus_path)?);
    let mut header = [0u8; 20];
    file.read_exact(&mut header)?;
    assert_eq!(&header[..8], b"PLOADB01");
    assert_eq!(crc32fast::hash(&header[..16]), word(&header[16..]));
    assert!(n <= word(&header[12..16]) as usize);

    let mut dict: HashMap<Box<str>, u32> = HashMap::new();
    let mut tokens: Vec<Box<str>> = Vec::new();
    let mut postings: Vec<Vec<u32>> = Vec::new();
    let mut last_doc: Vec<u32> = Vec::new();
    let mut word_entries: u64 = 0;
    let mut gram_entries: u64 = 0;
    let mut global_grams: HashSet<[char; 3]> = HashSet::new();
    let mut doc_grams: HashSet<[char; 3]> = HashSet::new();
    let mut brute = vec![0u64; cases.len()];
    let mut brute_docs: Vec<Vec<u32>> = vec![Vec::new(); cases.len()];
    let mut gram_candidates = vec![0u64; cases.len()];
    let mut catalog_hits = vec![0u64; cases.len()];
    let mut text_bytes: u64 = 0;
    let mut folded_changed_whitespace = 0u64;
    let mut bytes = Vec::new();

    for id in 0..n {
        let mut h = [0u8; 16];
        file.read_exact(&mut h)?;
        assert_eq!(crc32fast::hash(&h[..12]), word(&h[12..]));
        assert_eq!(word(&h[8..12]) as usize, id);
        let len = word(&h[..4]) as usize;
        assert!(len <= 4 * 1024 * 1024);
        bytes.resize(len, 0);
        file.read_exact(&mut bytes)?;
        assert_eq!(crc32fast::hash(&bytes), word(&h[4..8]));
        let stored: Stored = serde_json::from_slice(&bytes)?;
        let d = stored.document;
        text_bytes += d.text.len() as u64;
        let fields = [fold(&d.title), fold(&d.text)];
        // Invariant check: folding keeps whitespace positions (count per field).
        for (orig, f) in [&d.title, &d.text].iter().zip(fields.iter()) {
            let a = orig.chars().filter(|c| c.is_whitespace()).count();
            let b = f.chars().filter(|c| c.is_whitespace()).count();
            if a != b {
                folded_changed_whitespace += 1;
            }
        }
        let doc = id as u32;
        doc_grams.clear();
        for f in &fields {
            for tok in f.split_whitespace() {
                let tid = match dict.get(tok) {
                    Some(&t) => t,
                    None => {
                        let t = tokens.len() as u32;
                        let b: Box<str> = tok.into();
                        dict.insert(b.clone(), t);
                        tokens.push(b);
                        postings.push(Vec::new());
                        last_doc.push(u32::MAX);
                        t
                    }
                };
                if last_doc[tid as usize] != doc {
                    last_doc[tid as usize] = doc;
                    postings[tid as usize].push(doc);
                    word_entries += 1;
                }
            }
            grams_into(f, &mut doc_grams);
        }
        gram_entries += doc_grams.len() as u64;
        global_grams.extend(doc_grams.iter().copied());
        for (ci, (_, base, terms)) in cases.iter().enumerate() {
            if terms
                .iter()
                .all(|t| fields[0].contains(t.as_str()) || fields[1].contains(t.as_str()))
            {
                brute[ci] += 1;
                brute_docs[ci].push(doc);
            }
            if case_grams[ci].iter().all(|g| doc_grams.contains(g)) {
                gram_candidates[ci] += 1;
            }
            if catalog.entries[id].mask & (1u64 << base) != 0 {
                catalog_hits[ci] += 1;
            }
        }
    }
    let ingest_ms = started.elapsed().as_secs_f64() * 1000.0;

    let token_bytes: u64 = tokens.iter().map(|t| t.len() as u64).sum();
    let df1 = postings.iter().filter(|p| p.len() == 1).count();
    // Postings of a trigram index built over the dictionary instead of documents.
    let mut dict_gram_entries: u64 = 0;
    let mut tok_grams: HashSet<[char; 3]> = HashSet::new();
    for t in &tokens {
        tok_grams.clear();
        grams_into(t, &mut tok_grams);
        dict_gram_entries += tok_grams.len() as u64;
    }
    let max_df = postings.iter().map(|p| p.len()).max().unwrap_or(0);
    let summary = json!({
        "phase": "summary",
        "documents": n,
        "text_bytes": text_bytes,
        "folded_fields_whitespace_count_changed": folded_changed_whitespace,
        "dictionary_tokens": tokens.len(),
        "dictionary_token_bytes": token_bytes,
        "dictionary_tokens_df1": df1,
        "word_posting_entries": word_entries,
        "dictionary_trigram_posting_entries": dict_gram_entries,
        "max_token_df": max_df,
        "doc_trigram_posting_entries": gram_entries,
        "distinct_trigrams": global_grams.len(),
        "word_over_trigram_entries": word_entries as f64 / gram_entries as f64,
        "ingest_wall_ms": ingest_ms,
    });
    println!("{summary}");

    let mut all_equal = true;
    let mut rows: Vec<Value> = Vec::new();
    for (ci, (text, _, terms)) in cases.iter().enumerate() {
        let mut result: Option<Vec<bool>> = None;
        let mut term_rows = Vec::new();
        for t in terms {
            let tg: Vec<String> = {
                let mut s = HashSet::new();
                grams_into(t, &mut s);
                s.into_iter().map(|g| g.iter().collect()).collect()
            };
            let mut gram_counts: HashMap<&str, u64> = tg.iter().map(|g| (g.as_str(), 0u64)).collect();
            let mut matched_tokens = 0u64;
            let mut gram_dict_candidates = 0u64;
            let mut union_entries = 0u64;
            let mut docs = vec![false; n];
            for (tid, tok) in tokens.iter().enumerate() {
                if !tg.is_empty() && tg.iter().all(|g| tok.contains(g.as_str())) {
                    gram_dict_candidates += 1;
                }
                for g in &tg {
                    if tok.contains(g.as_str()) {
                        *gram_counts.get_mut(g.as_str()).unwrap() += 1;
                    }
                }
                if tok.contains(t.as_str()) {
                    matched_tokens += 1;
                    union_entries += postings[tid].len() as u64;
                    for &d in &postings[tid] {
                        docs[d as usize] = true;
                    }
                }
            }
            let term_docs = docs.iter().filter(|&&x| x).count();
            term_rows.push(json!({
                "term": t,
                "chars": t.chars().count(),
                "matched_dictionary_tokens": matched_tokens,
                "rarest_gram_tokens": gram_counts.values().min().copied(),
                "dictionary_trigram_candidates": if tg.is_empty() { Value::Null } else { json!(gram_dict_candidates) },
                "union_posting_entries": union_entries,
                "term_docs": term_docs,
            }));
            result = Some(match result {
                None => docs,
                Some(prev) => prev.iter().zip(docs.iter()).map(|(a, b)| *a && *b).collect(),
            });
        }
        let word_docs: Vec<u32> = result
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, x)| **x)
            .map(|(i, _)| i as u32)
            .collect();
        let equal = word_docs == brute_docs[ci];
        all_equal &= equal;
        let short = case_grams[ci].is_empty() || terms.iter().any(|t| t.chars().count() < 3);
        let row = json!({
            "phase": "case",
            "case": ci,
            "text": text,
            "brute_force_docs": brute[ci],
            "catalog_mask_docs": catalog_hits[ci],
            "word_path_docs": word_docs.len(),
            "word_path_equals_brute_force": equal,
            "doc_trigram_candidates": if short { Value::Null } else { json!(gram_candidates[ci]) },
            "doc_trigram_false_positives": if short { Value::Null } else { json!(gram_candidates[ci] - brute[ci]) },
            "terms": term_rows,
        });
        println!("{row}");
        rows.push(row);
    }
    println!(
        "{}",
        json!({"phase":"done","all_word_paths_equal_brute_force":all_equal,
               "total_wall_ms": started.elapsed().as_secs_f64()*1000.0})
    );
    Ok(())
}
