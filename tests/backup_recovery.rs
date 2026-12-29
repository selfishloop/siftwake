//! Backup and recovery from the command line, and killed at any moment: the
//! new folder is complete or does not open, the old one never changes.
use siftwake::{Database, Document, Guard, Key, Mutation};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};
use std::{fs, thread};

const DOCUMENTS: usize = 3000;

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("fdb-copy-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn put(n: usize) -> Mutation {
    let words: Vec<_> = (0..150)
        .map(|w| format!("kelime{}", (n * 31 + w * w) % 9973))
        .collect();
    Mutation::Put {
        document: Document {
            key: Key::new("shared", "files", &format!("d{n:05}")),
            title: format!("belge {n}"),
            text: words.join(" "),
            fields: BTreeMap::new(),
            links: vec![],
        },
        guard: Guard::Any,
    }
}
fn seed(dir: &Path) {
    let mut db = Database::open(dir).unwrap();
    for part in 0..3 {
        let from = part * DOCUMENTS / 3;
        db.commit((from..from + DOCUMENTS / 3).map(put).collect::<Vec<_>>())
            .unwrap();
    }
}
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    (fs::read_dir(dir).unwrap().map(|e| e.unwrap()))
        .filter(|e| e.file_name() != "LOCK")
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name, fs::read(e.path()).unwrap())
        })
        .collect()
}
fn command(from: &Path, mode: &str, to: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_siftwake"));
    command.arg(from).arg(mode).arg(to);
    command
}
fn report(output: &Output) -> serde_json::Value {
    let line: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    line["result"].clone()
}

#[test]
fn the_command_line_copies_and_recovers() {
    let temp = Temp::new("cli");
    let (from, backup, new) = (temp.0.join("db"), temp.0.join("backup"), temp.0.join("new"));
    seed(&from);
    let output = command(&from, "--backup", &backup).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(report(&output)["documents"], DOCUMENTS);
    let output = command(&from, "--recover", &new).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    fs::remove_dir_all(&new).unwrap();
    assert!(
        !command(&from, "--recover", &from)
            .output()
            .unwrap()
            .status
            .success()
    );

    // One damaged document: named, everything else saved, exit code 1.
    let (path, mut bytes) = (files(&backup).into_iter())
        .filter(|(name, _)| name.ends_with(".swdb"))
        .max_by_key(|(_, bytes)| bytes.len())
        .unwrap();
    let at = bytes.len() / 2;
    bytes[at] ^= 0x10;
    fs::write(backup.join(path), bytes).unwrap();
    let output = command(&backup, "--recover", &new).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let report = report(&output);
    assert_eq!(report["lost_documents"], 1, "{report}");
    assert_eq!(report["lost"][0]["collection"], "files");
    assert_eq!(report["documents"], DOCUMENTS - 1);
}

#[test]
fn a_killed_copy_is_complete_or_does_not_open() {
    const KILLS: u32 = 24;
    thread::scope(|scope| {
        for mode in ["--backup", "--recover"] {
            scope.spawn(move || {
                let temp = Temp::new(mode);
                let (from, to) = (temp.0.join("db"), temp.0.join("new"));
                seed(&from);
                // The first open may finish work a seed left; then it is calm.
                drop(Database::open(&from).unwrap());
                let before = files(&from);
                let start = Instant::now();
                assert!(command(&from, mode, &to).output().unwrap().status.success());
                let whole = start.elapsed();
                fs::remove_dir_all(&to).unwrap();
                let (mut nothing, mut refused, mut complete) = (0, 0, 0);
                for n in 0..KILLS {
                    let mut child = command(&from, mode, &to)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .unwrap();
                    // Kill it when its n-th file appears, or a little later.
                    let count = || fs::read_dir(&to).map_or(0, |d| d.count());
                    while count() <= (n / 2) as usize && child.try_wait().unwrap().is_none() {
                        thread::yield_now();
                    }
                    thread::sleep(Duration::from_millis(u64::from(n % 2) * 3));
                    let _ = child.kill();
                    child.wait().unwrap();
                    if mode == "--recover" {
                        assert!(files(&from) == before, "the source changed");
                    }
                    let started = fs::read_dir(&to).is_ok_and(|mut d| d.next().is_some());
                    if !started {
                        nothing += 1;
                    } else {
                        match Database::open(&to) {
                            Ok(db) => {
                                assert_eq!(db.stats().unwrap().documents, DOCUMENTS);
                                complete += 1;
                            }
                            Err(_) => refused += 1,
                        }
                    }
                    let _ = fs::remove_dir_all(&to);
                }
                println!(
                    "{mode} {whole:?}: nothing {nothing}, refused {refused}, complete {complete}"
                );
                assert!(refused >= 5, "{refused}");
                assert_eq!(
                    Database::open(&from).unwrap().stats().unwrap().documents,
                    DOCUMENTS
                );
            });
        }
    });
}
