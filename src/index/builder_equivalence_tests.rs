//! The builder path (packed keys, hashed chunks) emits exactly the grams of
//! the folded title and body, with each document's slot in their postings.
use super::*;
use crate::{Document, Key};

fn doc(id: u32, title: &str, text: &str) -> StoredDocument {
    StoredDocument {
        document: Document {
            key: Key::new(
                if id.is_multiple_of(5) {
                    "other"
                } else {
                    "shared"
                },
                "files",
                &format!("{id:05}"),
            ),
            title: title.into(),
            text: text.into(),
            fields: BTreeMap::from([("n".into(), serde_json::json!(id % 3))]),
            links: vec![],
        },
        version: 1,
    }
}

fn terms(index: &mut Index) -> Vec<(String, Vec<u32>)> {
    let mut out = Vec::new();
    index
        .visit_terms(|term, posting| {
            out.push((format!("{term:?}"), posting.iter().collect()));
            Ok(())
        })
        .unwrap();
    out
}

#[test]
fn builder_grams_match_the_folded_title_and_body() {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let words = [
        "kendisine",
        "çıkacağını",
        "İSTANBUL",
        "ışık",
        "東京🦀",
        "a\0b",
        "zx",
        "ve",
        "\u{10ffff}\u{10ffff}\u{10ffff}",
        "Straße",
        "ǅemal",
        "",
    ];
    let mut builder = Index::default();
    let mut expected: BTreeMap<(String, String), Vec<u32>> = BTreeMap::new();
    for id in 0..400u32 {
        let pick = |n: u64| words[(n % words.len() as u64) as usize];
        let title = format!("{} {}", pick(next()), pick(next()));
        let len = (next() % 300) as usize;
        let mut text: String = (0..len).map(|_| pick(next())).collect::<Vec<_>>().join(" ");
        if id % 7 == 0 {
            // Bodies above and below the 1024-byte packed extraction threshold.
            text = text.repeat(8);
        }
        let stored = doc(id, &title, &text);
        builder.add_builder(&stored).unwrap();
        let scope = &stored.document.key.scope;
        for gram in grams(&fold(&title)).union(&grams(&fold_body(&text))) {
            expected
                .entry((scope.clone(), gram.clone()))
                .or_default()
                .push(id);
        }
    }
    builder.seal_builder();
    let expected: Vec<_> = expected
        .into_iter()
        .map(|((scope, gram), ids)| {
            (
                format!("{:?}", crate::segment::Term::Gram(scope, gram)),
                ids,
            )
        })
        .collect();
    let got: Vec<_> = terms(&mut builder)
        .into_iter()
        .filter(|(term, _)| term.starts_with("Gram("))
        .collect();
    assert_eq!(got, expected);
}
