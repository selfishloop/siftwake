//! Power-loss model of one database folder.
//!
//! At every reported operation the recorder knows, per file, the bytes of
//! its last sync and its current bytes, and which name changes (create,
//! rename, remove) no directory sync has covered yet. A power loss may keep
//! or lose each of those independently, so one point gives many folder
//! states. They are collected (equal ones once) and opened by the test.
//!
//! Two models of names: `Posix` keeps any subset of the uncovered changes;
//! `Journal` (NTFS, ext4) keeps a prefix of them, and syncing any file also
//! makes all earlier name changes durable.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

type Bytes = Arc<Vec<u8>>;
const SECTOR: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Names {
    Posix,
    Journal,
}

/// A folder a power loss may leave, and what the workload had done by then.
pub(crate) struct State {
    pub files: BTreeMap<String, Bytes>,
    pub acknowledged: usize,
    pub in_flight: bool,
    pub point: String,
}

struct Inode {
    synced: Option<Bytes>,
    current: Bytes,
}
#[derive(Clone)]
enum Change {
    Create(String, usize),
    Rename(String, String, usize),
    Remove(String),
}
pub(crate) struct Recorder {
    names: Names,
    /// Pretend syncs of files whose name ends so never reached the disk:
    /// shows that the test sees a missing sync.
    ignored: Option<&'static str>,
    inodes: Vec<Inode>,
    live: BTreeMap<String, usize>,
    durable: BTreeMap<String, usize>,
    pending: Vec<Change>,
    acknowledged: usize,
    in_flight: bool,
    random: u64,
    seen: HashSet<u64>,
    interned: HashMap<u64, Bytes>,
    pub points: usize,
    pub states: Vec<State>,
}

static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static FOLDERS: Mutex<BTreeMap<PathBuf, Recorder>> = Mutex::new(BTreeMap::new());

fn folders() -> MutexGuard<'static, BTreeMap<PathBuf, Recorder>> {
    FOLDERS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Records `dir` (canonical) until `finish`.
pub(crate) fn start(dir: &Path, names: Names, ignored: Option<&'static str>) {
    ACTIVE.fetch_add(1, Ordering::SeqCst);
    folders().insert(
        dir.to_owned(),
        Recorder {
            names,
            ignored,
            inodes: Vec::new(),
            live: BTreeMap::new(),
            durable: BTreeMap::new(),
            pending: Vec::new(),
            acknowledged: 0,
            in_flight: false,
            random: 0x9E37_79B9_7F4A_7C15,
            seen: HashSet::new(),
            interned: HashMap::new(),
            points: 0,
            states: Vec::new(),
        },
    );
}
pub(crate) fn finish(dir: &Path) -> Recorder {
    ACTIVE.fetch_sub(1, Ordering::SeqCst);
    folders().remove(dir).unwrap()
}
/// The workload starts (`true`) or has had acknowledged (`false`) its next
/// transaction.
pub(crate) fn transaction(dir: &Path, started: bool) {
    let mut folders = folders();
    let r = folders.get_mut(dir).unwrap();
    r.in_flight = started;
    r.acknowledged += usize::from(!started);
    r.point(dir, if started { "before call" } else { "after ack" });
}

fn with<T>(path: &Path, f: impl FnOnce(&mut Recorder, &Path, &str) -> T) -> Option<T> {
    if ACTIVE.load(Ordering::SeqCst) == 0 {
        return None;
    }
    let (dir, name) = (path.parent()?, path.file_name()?.to_str()?);
    let mut folders = folders();
    let recorder = folders.get_mut(dir)?;
    Some(f(recorder, dir, name))
}
pub(crate) fn synced(file: &File) {
    if ACTIVE.load(Ordering::SeqCst) == 0 {
        return;
    }
    let Some(path) = path_of(file) else { return };
    with(&path, |r, dir, name| {
        // States of the moment before the sync took effect.
        r.point(dir, &format!("sync {name}"));
        if r.ignored.is_some_and(|end| name.ends_with(end)) {
            return;
        }
        if let Some(&id) = r.live.get(name) {
            r.inodes[id].synced = Some(r.inodes[id].current.clone());
        }
        if r.names == Names::Journal {
            r.settle();
        }
        r.point(dir, &format!("synced {name}"));
    });
}
pub(crate) fn renamed(
    from: &Path,
    to: &Path,
    operation: impl FnOnce() -> std::io::Result<()>,
) -> Option<std::io::Result<()>> {
    with(from, |r, dir, name| {
        r.point(dir, &format!("rename {name}"));
        operation()?;
        let to = to.file_name().unwrap().to_str().unwrap().to_owned();
        if let Some(id) = r.live.remove(name) {
            r.live.insert(to.clone(), id);
            r.pending
                .push(Change::Rename(name.to_owned(), to.clone(), id));
        }
        r.point(dir, &format!("renamed {to}"));
        Ok(())
    })
}
pub(crate) fn removed(
    path: &Path,
    operation: impl FnOnce() -> std::io::Result<()>,
) -> Option<std::io::Result<()>> {
    with(path, |r, dir, name| {
        r.point(dir, &format!("remove {name}"));
        operation()?;
        if r.live.remove(name).is_some() {
            r.pending.push(Change::Remove(name.to_owned()));
        }
        r.point(dir, &format!("removed {name}"));
        Ok(())
    })
}
/// A directory sync, or a write-through rename on Windows.
pub(crate) fn directory_synced(dir: &Path) {
    with(&dir.join("x"), |r, dir, _| {
        r.point(dir, "sync folder");
        r.settle();
        r.point(dir, "synced folder");
    });
}

impl Recorder {
    fn next(&mut self, below: usize) -> usize {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        (self.random % below as u64) as usize
    }
    fn intern(&mut self, bytes: Vec<u8>) -> Bytes {
        let key = hash(&bytes);
        self.interned
            .entry(key)
            .or_insert_with(|| Arc::new(bytes))
            .clone()
    }
    fn settle(&mut self) {
        for change in std::mem::take(&mut self.pending) {
            apply(&mut self.durable, &change);
        }
    }
    /// Current names and bytes of the folder.
    fn observe(&mut self, dir: &Path) {
        let mut names = HashSet::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            // Deleted or replaced meanwhile by another engine thread.
            let Ok(bytes) = std::fs::read(dir.join(&name)) else {
                continue;
            };
            let bytes = self.intern(bytes);
            names.insert(name.clone());
            match self.live.get(&name) {
                Some(&id) => self.inodes[id].current = bytes,
                None => {
                    let id = self.inodes.len();
                    self.inodes.push(Inode {
                        synced: None,
                        current: bytes,
                    });
                    self.live.insert(name.clone(), id);
                    self.pending.push(Change::Create(name, id));
                }
            }
        }
        let gone: Vec<_> = self
            .live
            .keys()
            .filter(|n| !names.contains(*n) && !dir.join(n).exists())
            .cloned()
            .collect();
        for name in gone {
            self.live.remove(&name);
            self.pending.push(Change::Remove(name));
        }
    }
    /// Adds the states a power loss may leave now.
    fn point(&mut self, dir: &Path, what: &str) {
        self.points += 1;
        self.observe(dir);
        let pending = self.pending.clone();
        // All names or none, with every kind of content; then random mixes.
        for mode in 0..6 {
            self.add(pending.iter(), Some(mode), what);
        }
        self.add([].iter(), Some(0), what);
        for _ in 0..4 {
            let kept: Vec<_> = match self.names {
                Names::Journal => {
                    let n = self.next(pending.len() + 1);
                    pending[..n].to_vec()
                }
                Names::Posix => pending
                    .iter()
                    .filter(|_| self.next(2) == 0)
                    .cloned()
                    .collect(),
            };
            self.add(kept.iter(), None, what);
        }
    }
    fn add<'a>(&mut self, kept: impl Iterator<Item = &'a Change>, mode: Option<usize>, what: &str) {
        let mut names = self.durable.clone();
        for change in kept {
            apply(&mut names, change);
        }
        let mut files = BTreeMap::new();
        for (name, id) in names {
            let mode = mode.unwrap_or_else(|| self.next(6));
            let bytes = self.content(id, mode);
            files.insert(name, bytes);
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (name, bytes) in &files {
            name.hash(&mut h);
            (Arc::as_ptr(bytes) as usize).hash(&mut h);
        }
        (self.acknowledged, self.in_flight).hash(&mut h);
        if self.seen.insert(h.finish()) {
            self.states.push(State {
                files,
                acknowledged: self.acknowledged,
                in_flight: self.in_flight,
                point: what.to_owned(),
            });
        }
    }
    /// What the disk may hold of a file: its synced bytes always, of the
    /// later ones nothing, all, the size only (zeros), a part, or a part
    /// followed by zeros, or any of its sectors.
    fn content(&mut self, id: usize, mode: usize) -> Bytes {
        let inode = &self.inodes[id];
        let old = inode.synced.clone().unwrap_or_default();
        let new = inode.current.clone();
        if old == new {
            return new;
        }
        let same = old.iter().zip(new.iter()).take_while(|(a, b)| a == b);
        let start = same.count();
        let half = start + (new.len() - start) / 2;
        let bytes = match mode {
            0 => return old,
            1 => return new,
            2 => {
                let mut b = old.to_vec();
                b.resize(new.len(), 0);
                b
            }
            3 => {
                let mut b = new[..half].to_vec();
                b.extend_from_slice(old.get(half..).unwrap_or_default());
                b
            }
            4 => {
                let mut b = new[..half / SECTOR * SECTOR].to_vec();
                b.extend_from_slice(old.get(b.len()..).unwrap_or_default());
                b.resize(b.len().max(new.len()), 0);
                b
            }
            _ => {
                let mut b = old.to_vec();
                b.resize(new.len(), 0);
                for at in (0..new.len()).step_by(SECTOR) {
                    if self.next(2) == 0 {
                        let end = (at + SECTOR).min(new.len());
                        b[at..end].copy_from_slice(&new[at..end]);
                    }
                }
                b
            }
        };
        self.intern(bytes)
    }
}

fn apply(names: &mut BTreeMap<String, usize>, change: &Change) {
    match change {
        Change::Create(name, id) => {
            names.insert(name.clone(), *id);
        }
        Change::Rename(from, to, id) => {
            names.remove(from);
            names.insert(to.clone(), *id);
        }
        Change::Remove(name) => {
            names.remove(name);
        }
    }
}
fn hash(bytes: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

#[cfg(windows)]
fn path_of(file: &File) -> Option<PathBuf> {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFinalPathNameByHandleW(
            file: *mut std::ffi::c_void,
            path: *mut u16,
            len: u32,
            flags: u32,
        ) -> u32;
    }
    let mut buffer = vec![0u16; 4096];
    // SAFETY: the handle is open and `buffer` holds `buffer.len()` u16s.
    let len = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            0,
        )
    } as usize;
    (len != 0 && len < buffer.len())
        .then(|| PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len])))
}
#[cfg(target_os = "linux")]
fn path_of(file: &File) -> Option<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()
}
#[cfg(not(any(windows, target_os = "linux")))]
fn path_of(_file: &File) -> Option<PathBuf> {
    None
}
