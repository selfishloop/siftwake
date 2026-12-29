//! Ranges answered by the order cache of their field.
use super::*;
use crate::{Document, Guard, Hits, Key, Match, Mutation, Query, Range};

/// A page of an order cache that changed after the cache was checked: the
/// documents answer instead, and the cache is no longer used.
#[test]
fn a_cache_damaged_while_in_use_gives_way_to_the_documents() {
    for field in ["mtime", "size"] {
        let dir = std::env::temp_dir().join(format!(
            "siftwake-range-cache-{field}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let options = crate::Options {
            sorted_fields: vec![field.into()],
            ..crate::Options::default()
        };
        let mut db = Database::open_with_options(&dir, options.clone()).unwrap();
        let put = |n: i64| Mutation::Put {
            document: Document {
                key: Key::new("shared", "files", &format!("{n:05}")),
                title: String::new(),
                text: "kartal".into(),
                fields: [(field.to_string(), (n * 7919 % 100_003).into())].into(),
                links: vec![],
            },
            guard: Guard::Any,
        };
        db.commit((0..3000).map(put).collect::<Vec<_>>()).unwrap();
        db.maintain_idle().unwrap();
        drop(db);
        let _room = crate::segment::order::without_held_values();
        let db = Database::open_with_options(&dir, options).unwrap();
        let mut q = Query::new("shared");
        (q.text, q.matching, q.hits) = ("kartal".into(), Match::Word, Hits::Keys);
        (q.count, q.limit) = (crate::Count::Exact, 1000);
        q.ranges = vec![Range {
            field: field.into(),
            min: 50_000,
            max: i64::MAX,
        }];
        let want = (0..3000).filter(|n| n * 7919 % 100_003 >= 50_000).count();
        assert_eq!(db.search(&q).unwrap().total.count(), want);
        let run = db.runs.iter().find(|r| r.index.len() == 3000).unwrap();
        assert!(run.index.field_values(field, false).unwrap().is_some());
        let path = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| {
                let name = p.file_name().unwrap().to_str().unwrap();
                name.ends_with(".order.idx") || name.contains(".sort-")
            })
            .unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        for at in (96 + 16..3000 * 8).step_by(512) {
            bytes[at] ^= 0x55;
        }
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(db.search(&q).unwrap().total.count(), want, "{field}");
        assert!(run.index.field_values(field, true).unwrap().is_none());
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
