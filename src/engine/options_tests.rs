//! Settings given in `Options` reach the open handle as the former setters
//! set them.
use super::*;

#[test]
fn open_time_settings_reach_the_handle() {
    let dir = std::env::temp_dir().join(format!("siftwake-option-fields-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let db = Database::open(&dir).unwrap();
    assert!(db.revision_reclamation);
    assert!(!db.streamed_wal_layer);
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
    assert!(db.streamed_wal_layer);
    assert!(db.derived.disabled);
    drop(db);
    fs::remove_dir_all(&dir).unwrap();
}

/// Processes started on another thread hold a copy of every handle for a
/// moment; the directory lock must not outlive its database there.
#[test]
fn a_closed_database_opens_again_while_processes_start() {
    let dir = std::env::temp_dir().join(format!("fdb-relock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                    let child = child.arg("--list").arg("no-such-test");
                    child.stdout(std::process::Stdio::null()).status().unwrap();
                }
            });
        }
        let refused = (0..300).find_map(|n| match super::Database::open(&dir) {
            Ok(_) => None,
            Err(e) => Some(format!("open {n}: {e}")),
        });
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(refused, None);
    });
    let _ = std::fs::remove_dir_all(&dir);
}
