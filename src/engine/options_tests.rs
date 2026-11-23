//! Settings given in `Options` reach the open handle as the former setters
//! set them.
use super::*;

#[test]
fn open_time_settings_reach_the_handle() {
    let dir = std::env::temp_dir().join(format!("siftwake-option-fields-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let db = Database::open(&dir).unwrap();
    assert!(db.revision_reclamation);
    #[cfg(feature = "bounded-engine")]
    assert!(!db.streamed_wal_layer);
    #[cfg(feature = "word-dictionary")]
    assert!(!db.derived.disabled);
    drop(db);
    let db = Database::open_with_options(
        &dir,
        Options {
            revision_reclamation: false,
            streamed_wal_layer: true,
            derived_indexes: false,
            ..Options::default()
        },
    )
    .unwrap();
    assert!(!db.revision_reclamation);
    #[cfg(feature = "bounded-engine")]
    assert!(db.streamed_wal_layer);
    #[cfg(feature = "word-dictionary")]
    assert!(db.derived.disabled);
    drop(db);
    fs::remove_dir_all(&dir).unwrap();
}
