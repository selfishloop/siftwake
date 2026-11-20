//! Experimental derived mtime order (SWORD001) for one immutable run.
//!
//! Per slot the signed `fields.mtime` value, and the live slots ordered by
//! `mtime DESC, slot ASC`. Slot order is key order inside a run, so this is
//! `mtime DESC, key ASC`. A missing or non-integer mtime sorts as `i64::MIN`.
//! The file is a disposable cache bound to its run's manifest identity; a
//! missing, stale or unreadable header leaves the run without ranked order.
use super::words::Binding;
use super::{DiskIndex, Error, File, Path, Result, read_at};
use crate::format::crc;
use std::io::Write;

const MAGIC: &[u8; 8] = b"SWORD001";
const VERSION: u32 = 1;
const HEADER: u64 = 96;
pub(crate) const SUFFIX: &str = "order.idx";

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

pub(crate) struct Columns {
    pub mtime: Vec<i64>,
    /// Live slots, `mtime DESC, slot ASC`.
    pub order: Vec<u32>,
}

pub(crate) struct OrderIndex {
    file: File,
    slots: u64,
    live: u64,
    data_crc: u32,
    columns: std::sync::OnceLock<Columns>,
    pub(crate) bytes: u64,
}

/// Value used for ordering one stored document.
pub(crate) fn document_mtime(
    fields: &std::collections::BTreeMap<String, serde_json::Value>,
) -> i64 {
    fields
        .get("mtime")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(i64::MIN)
}

impl OrderIndex {
    /// Header and binding only; the columns are read and checked on first use.
    pub(crate) fn load(path: &Path, binding: Binding) -> Result<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut h = [0u8; HEADER as usize];
        if size < HEADER {
            return Err(Error::Corrupt("order cache length".into()));
        }
        read_at(&file, 0, &mut h)?;
        if &h[..8] != MAGIC || u32_at(&h, 8) != VERSION || crc(&h[..92]) != u32_at(&h, 92) {
            return Err(Error::Corrupt("order cache header/version".into()));
        }
        let found = Binding {
            run: u64_at(&h, 16),
            end: u64_at(&h, 24),
            checksum: u32_at(&h, 32),
            sequence: u64_at(&h, 40),
            slots: u64_at(&h, 48),
        };
        if found != binding {
            return Err(Error::Corrupt("order cache run binding".into()));
        }
        let live = u64_at(&h, 56);
        if live > found.slots || size != HEADER + found.slots * 8 + live * 4 {
            return Err(Error::Corrupt("order cache section bounds".into()));
        }
        Ok(Self {
            file,
            slots: found.slots,
            live,
            data_crc: u32_at(&h, 64),
            columns: std::sync::OnceLock::new(),
            bytes: size,
        })
    }

    pub(crate) fn live(&self) -> u64 {
        self.live
    }

    pub(crate) fn columns(&self) -> Result<&Columns> {
        if let Some(c) = self.columns.get() {
            return Ok(c);
        }
        let mut bytes = vec![0u8; (self.slots * 8 + self.live * 4) as usize];
        read_at(&self.file, HEADER, &mut bytes)?;
        if crc(&bytes) != self.data_crc {
            return Err(Error::Corrupt("order cache checksum mismatch".into()));
        }
        let (m, o) = bytes.split_at(self.slots as usize * 8);
        let mtime: Vec<i64> = m
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| i64::from_le_bytes(*b))
            .collect();
        let order: Vec<u32> = o
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect();
        let mut seen = vec![false; self.slots as usize];
        for pair in order.windows(2) {
            let (a, b) = (pair[0] as usize, pair[1] as usize);
            if a >= mtime.len() || b >= mtime.len() || (mtime[a], b) <= (mtime[b], a) {
                return Err(Error::Corrupt("order cache sort order".into()));
            }
        }
        for &s in &order {
            let s = s as usize;
            if s >= seen.len() || seen[s] {
                return Err(Error::Corrupt("order cache slot".into()));
            }
            seen[s] = true;
        }
        let _ = self.columns.set(Columns { mtime, order });
        Ok(self.columns.get().unwrap())
    }
}

/// Build from the run's checked documents and publish atomically.
pub(crate) fn build(index: &DiskIndex, path: &Path, binding: Binding) -> Result<u64> {
    if binding.slots != index.len() as u64 {
        return Err(Error::Invalid("order cache slot binding".into()));
    }
    let mut mtime = vec![i64::MIN; index.len()];
    let mut live = Vec::new();
    for id in 0..index.len() as u32 {
        if index.deleted(id) {
            continue;
        }
        let stored = index.read_document(id)?;
        mtime[id as usize] = document_mtime(&stored.document.fields);
        live.push(id);
    }
    write(path, binding, mtime, live)
}

/// Publish an order cache from a per-slot mtime column and the live slots in
/// slot order, collected by a pass that already reads each document.
pub(crate) fn write(
    path: &Path,
    binding: Binding,
    mtime: Vec<i64>,
    mut live: Vec<u32>,
) -> Result<u64> {
    if binding.slots != mtime.len() as u64 {
        return Err(Error::Invalid("order cache slot binding".into()));
    }
    live.sort_by(|&a, &b| mtime[b as usize].cmp(&mtime[a as usize]).then(a.cmp(&b)));
    let mut data = Vec::with_capacity(mtime.len() * 8 + live.len() * 4);
    for m in &mtime {
        data.extend_from_slice(&m.to_le_bytes());
    }
    for s in &live {
        data.extend_from_slice(&s.to_le_bytes());
    }
    let mut h = [0u8; HEADER as usize];
    h[..8].copy_from_slice(MAGIC);
    h[8..12].copy_from_slice(&VERSION.to_le_bytes());
    h[16..24].copy_from_slice(&binding.run.to_le_bytes());
    h[24..32].copy_from_slice(&binding.end.to_le_bytes());
    h[32..36].copy_from_slice(&binding.checksum.to_le_bytes());
    h[40..48].copy_from_slice(&binding.sequence.to_le_bytes());
    h[48..56].copy_from_slice(&binding.slots.to_le_bytes());
    h[56..64].copy_from_slice(&(live.len() as u64).to_le_bytes());
    h[64..68].copy_from_slice(&crc(&data).to_le_bytes());
    let header_crc = crc(&h[..92]);
    h[92..96].copy_from_slice(&header_crc.to_le_bytes());

    // Same scratch name family that strict open already removes.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stem = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.split_once('.'))
        .map(|(stem, _)| stem.to_owned())
        .ok_or_else(|| Error::Invalid("order cache path".into()))?;
    let temporary = path.with_file_name(format!(
        "{stem}.build-{}-{}-1",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let result = (|| -> Result<()> {
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        output.write_all(&h)?;
        output.write_all(&data)?;
        output.sync_all()?;
        drop(output);
        #[cfg(test)]
        if let Some(marker) = std::env::var_os("FDB_TEST_ORDER_MARKER") {
            std::fs::write(marker, "temporary")?;
            loop {
                std::thread::park();
            }
        }
        std::fs::rename(&temporary, path)?;
        crate::manifest::sync_dir(path.parent().unwrap_or(Path::new(".")))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result?;
    Ok(HEADER + data.len() as u64)
}

#[cfg(test)]
mod tests {
    use crate::{Database, Document, Guard, Key, Mutation, Query};
    use std::collections::BTreeMap;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn put(id: &str, mtime: i64) -> Mutation {
        Mutation::Put {
            document: Document {
                key: Key::new("shared", "files", id),
                title: String::new(),
                text: "dosya".into(),
                fields: BTreeMap::from([("mtime".into(), mtime.into())]),
                links: vec![],
            },
            guard: Guard::Any,
        }
    }
    fn newest(db: &Database) -> Vec<String> {
        let mut q = Query::new("shared");
        q.collection = Some("files".into());
        q.limit = 10;
        db.search_recent(&q)
            .unwrap()
            .hits
            .into_iter()
            .map(|d| d.document.key.id)
            .collect()
    }

    #[test]
    #[ignore = "subprocess helper, started by process_kill_during_build"]
    fn build_child() {
        let path = std::env::var_os("FDB_TEST_ORDER_ROOT").unwrap();
        let mut db = Database::open(path).unwrap();
        db.prepare_order_indexes().unwrap();
        unreachable!("the parent kills this process before publication");
    }

    #[test]
    fn process_kill_during_build_keeps_ranked_results_and_cleans_scratch() {
        let dir = std::env::temp_dir().join(format!("siftwake-order-kill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut db = Database::open(&dir).unwrap();
            db.commit(vec![put("a", 5), put("b", 9), put("c", 5)])
                .unwrap();
            db.flush().unwrap();
        }
        let marker = dir.join("stage.marker");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "segment::order::tests::build_child", "--ignored"])
            .env("FDB_TEST_ORDER_ROOT", &dir)
            .env("FDB_TEST_ORDER_MARKER", &marker)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while !marker.exists() {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "child did not reach stage"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        child.kill().unwrap();
        child.wait().unwrap();
        std::fs::remove_file(&marker).unwrap();
        let names = || -> Vec<String> {
            std::fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        };
        assert!(
            names().iter().any(|n| n.contains(".build-")),
            "scratch file expected"
        );
        assert!(!names().iter().any(|n| n.ends_with(".order.idx")));
        let mut db = Database::open(&dir).unwrap();
        assert!(
            !names().iter().any(|n| n.contains(".build-")),
            "open removes scratch"
        );
        assert_eq!(db.order_index_bytes(), 0);
        assert_eq!(newest(&db), vec!["b", "a", "c"]);
        db.prepare_order_indexes().unwrap();
        drop(db);
        let db = Database::open(&dir).unwrap();
        assert!(db.order_index_bytes() > 0);
        assert_eq!(newest(&db), vec!["b", "a", "c"]);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
