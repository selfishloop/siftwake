//! Derived per-run order caches for one immutable run.
//!
//! * **SWORD001** (`run-….order.idx`): `fields.mtime`, used by
//!   `search_recent`.
//! * **SWSRT001** (`run-….sort-<crc32(field)>.idx`): any integer field, used
//!   by `search_sorted`. Same layout plus the field name after the header; the
//!   name must match byte for byte, so a name-hash collision is never used.
//!
//! Per slot the signed field value, and the live slots ordered by
//! `value DESC, slot ASC`. Slot order is key order inside a run, so this is
//! `value DESC, key ASC`. A missing or non-integer value is `i64::MIN`
//! ("missing"; an actual `i64::MIN` is treated the same). The file is a
//! disposable cache bound to its run's manifest identity; a missing, stale or
//! unreadable file leaves the run on the exhaustive ranked path.
use super::words::Binding;
use super::{DiskIndex, Error, File, Path, Result, read_at};
use crate::format::crc;
use std::io::Write;

const MAGIC: &[u8; 8] = b"SWORD001";
const FIELD_MAGIC: &[u8; 8] = b"SWSRT001";
const VERSION: u32 = 1;
const HEADER: u64 = 96;
pub(crate) const SUFFIX: &str = "order.idx";
/// Field names are document field names: at most 256 bytes.
pub(crate) const MAX_FIELD: usize = 256;

/// File suffix of the SWSRT001 cache of `field`.
pub(crate) fn field_suffix(field: &str) -> String {
    format!("sort-{:08x}.idx", crc(field.as_bytes()))
}

/// Field name of a SWSRT001 file whose header and name checks pass. An error
/// is one of the device: it says nothing about the file.
pub(crate) fn read_field_name(path: &Path) -> Result<Option<String>> {
    match field_name(&File::open(path)?) {
        Err(Error::Corrupt(_)) => Ok(None),
        result => result,
    }
}

fn field_name(file: &File) -> Result<Option<String>> {
    let mut h = [0u8; HEADER as usize];
    read_at(file, 0, &mut h)?;
    if &h[..8] != FIELD_MAGIC || u32_at(&h, 8) != VERSION || crc(&h[..92]) != u32_at(&h, 92) {
        return Ok(None);
    }
    let len = u32_at(&h, 68) as usize;
    if len == 0 || len > MAX_FIELD {
        return Ok(None);
    }
    let mut name = vec![0u8; len];
    read_at(file, HEADER, &mut name)?;
    if crc(&name) != u32_at(&h, 72) {
        return Ok(None);
    }
    Ok(String::from_utf8(name).ok())
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// Bytes of a cache file with a checksum of their own. Small, because the
/// values of a few hits are spread over the whole file.
const PAGE: usize = 1024;
/// Pages read at once where a reader goes through the file in order.
const AHEAD: usize = 16;
/// Pages a reader may pass over and still count as going in order: the values
/// of a word in some hundred documents are on most pages, not on each.
const GAP: u64 = 4;
/// Places of the file one reader keeps.
const WINDOWS: usize = 8;
/// Files of at most this many slots keep their values in memory once sorted
/// by: a read per hit would cost more than the rest of a small search.
const HELD_SLOTS: u64 = 64 * 1024;
/// Bytes of such values in the whole process; past it, pages are read.
const HELD_BYTES: usize = 1 << 20;
static HELD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Steps of a walk along the order that take as long as reading and checking
/// one page (1 million documents, Linux: 128 to 512 are the same, 64 is slower).
const PAGE_STEPS: usize = 256;

/// Values kept in memory, counted in `HELD` until dropped.
struct Held(Vec<i64>);
impl Held {
    /// Takes all room, so that readers go to the file until this is dropped.
    #[cfg(test)]
    fn all_room() -> Vec<Self> {
        std::iter::from_fn(|| Self::reserve(16)).collect()
    }
    /// None when `HELD_BYTES` has no room for `slots` more.
    fn reserve(slots: usize) -> Option<Self> {
        use std::sync::atomic::Ordering::Relaxed;
        let bytes = slots * size_of::<i64>();
        let mut held = HELD.load(Relaxed);
        // Asked again by every search that found no room: no memory before it.
        while held + bytes <= HELD_BYTES {
            match HELD.compare_exchange_weak(held, held + bytes, Relaxed, Relaxed) {
                Ok(_) => return Some(Self(vec![i64::MIN; slots])),
                Err(now) => held = now,
            }
        }
        None
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        let bytes = self.0.len() * size_of::<i64>();
        HELD.fetch_sub(bytes, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Columns their writer holds in memory.
pub(crate) struct Columns {
    /// Per slot value; `i64::MIN` when missing.
    pub values: Vec<i64>,
    /// Live slots, `value DESC, slot ASC`.
    pub order: Vec<u32>,
}

pub(crate) struct OrderIndex {
    /// None for columns built in memory by the writer (`from_columns`).
    file: Option<super::handles::RunFile>,
    /// Bytes of the field name after the header (0 for SWORD001).
    name_len: u64,
    slots: u64,
    live: u64,
    data_crc: u32,
    columns: Option<Columns>,
    checked: std::sync::OnceLock<Checked>,
    held: std::sync::OnceLock<Held>,
    /// A page read after the check no longer matched it.
    damaged: std::sync::atomic::AtomicBool,
    pub(crate) bytes: u64,
}

/// What one pass over a file whose checksum matched leaves in memory.
struct Checked {
    /// Per page of the columns, so that every later read is checked too.
    pages: Vec<u32>,
    /// Slots with a value: live slots without one end the order.
    present: u64,
}

/// Reads single values of the columns, from memory or a few pages of the file.
pub(crate) struct Reader<O> {
    order: O,
    windows: Vec<Window>,
    /// The window used last.
    last: usize,
    clock: u64,
    loads: usize,
}
/// Neighbouring pages of the file, read and checked.
#[derive(Default)]
struct Window {
    from: u64,
    used: u64,
    bytes: Vec<u8>,
}
impl Window {
    #[inline]
    fn get<const N: usize>(&self, at: u64) -> Option<[u8; N]> {
        let at = usize::try_from(at.checked_sub(self.from)?).ok()?;
        self.bytes.get(at..)?.first_chunk().copied()
    }
}
impl<O: std::ops::Deref<Target = OrderIndex>> Reader<O> {
    /// Live slots.
    pub(crate) fn len(&self) -> usize {
        self.order.live as usize
    }
    /// How many slots of the order have a value; the missing ones follow.
    pub(crate) fn present(&self) -> usize {
        match (&self.order.columns, self.order.checked.get()) {
            (Some(c), _) => c
                .order
                .partition_point(|&s| c.values[s as usize] != i64::MIN),
            (_, checked) => checked.map_or(0, |c| c.present) as usize,
        }
    }
    /// What reading the values of `records` slots costs, in steps of a walk
    /// along the order: from memory about two each, from the file mostly the
    /// pages they are on.
    pub(crate) fn ranking_steps(&self, records: usize) -> usize {
        let memory = self.order.columns.is_some() || self.order.held.get().is_some();
        let pages = if memory {
            0
        } else {
            records.min((self.order.slots as usize * 8).div_ceil(PAGE))
        };
        records * 2 + pages * PAGE_STEPS
    }
    /// Reads of the file so far.
    pub(crate) fn loads(&self) -> usize {
        self.loads
    }
    /// The value of a slot; `i64::MIN` when missing.
    pub(crate) fn value(&mut self, slot: u32) -> Result<i64> {
        if u64::from(slot) >= self.order.slots {
            return Err(Error::Corrupt("order cache slot".into()));
        }
        if let Some(c) = &self.order.columns {
            return Ok(c.values[slot as usize]);
        }
        if let Some(held) = self.order.held.get() {
            return Ok(held.0[slot as usize]);
        }
        Ok(i64::from_le_bytes(self.at(u64::from(slot) * 8)?))
    }
    /// The slot at a position of `value DESC, slot ASC`.
    pub(crate) fn slot(&mut self, at: usize) -> Result<u32> {
        if let Some(c) = &self.order.columns {
            return Ok(c.order[at]);
        }
        let slot = u32::from_le_bytes(self.at(self.order.slots * 8 + at as u64 * 4)?);
        if u64::from(slot) >= self.order.slots {
            return Err(Error::Corrupt("order cache slot".into()));
        }
        Ok(slot)
    }
    /// How many of the `most` positions from `at` on are slots without a bit
    /// in `bits`, one after the other. Ends early where the pages read end.
    pub(crate) fn without(&mut self, at: usize, most: usize, bits: &[u64]) -> Result<usize> {
        if most == 0 {
            return Ok(0);
        }
        // A slot out of range ends the count: `slot` refuses it.
        let absent = |slot: u32| {
            (bits.get(slot as usize / 64)).is_some_and(|word| word & (1 << (slot % 64)) == 0)
        };
        if let Some(c) = &self.order.columns {
            let slots = c.order[at..].iter().take(most);
            return Ok(slots.take_while(|&&slot| absent(slot)).count());
        }
        self.slot(at)?;
        let window = &self.windows[self.last];
        let from = (self.order.slots * 8 + at as u64 * 4 - window.from) as usize;
        let slots = window.bytes[from..].as_chunks::<4>().0.iter().take(most);
        Ok(slots
            .take_while(|slot| absent(u32::from_le_bytes(**slot)))
            .count())
    }
    #[inline]
    fn at<const N: usize>(&mut self, at: u64) -> Result<[u8; N]> {
        if let Some(value) = self.windows.get(self.last).and_then(|w| w.get(at)) {
            return Ok(value);
        }
        self.find(at)
    }
    fn find<const N: usize>(&mut self, at: u64) -> Result<[u8; N]> {
        self.clock += 1;
        let found = self.windows.iter().position(|w| w.get::<N>(at).is_some());
        self.last = match found {
            Some(n) => n,
            None => self.load(at / PAGE as u64)?,
        };
        let window = &mut self.windows[self.last];
        window.used = self.clock;
        window
            .get(at)
            .ok_or_else(|| Error::Corrupt("order cache position".into()))
    }
    /// Reads `page`, and more after it when a window ends shortly before it.
    fn load(&mut self, page: u64) -> Result<usize> {
        self.loads += 1;
        let from = page * PAGE as u64;
        let ends = |w: &Window| {
            let end = w.from + w.bytes.len() as u64;
            (end..=end + GAP * PAGE as u64).contains(&from)
        };
        let (n, pages) = if let Some(n) = self.windows.iter().position(ends) {
            let pages = self.windows[n].bytes.len().div_ceil(PAGE) * 2;
            (n, pages.clamp(1, AHEAD))
        } else if self.windows.len() < WINDOWS {
            self.windows.push(Window::default());
            (self.windows.len() - 1, 1)
        } else {
            let oldest = (0..WINDOWS).min_by_key(|&n| self.windows[n].used);
            (oldest.unwrap(), 1)
        };
        let window = &mut self.windows[n];
        window.from = from;
        if let Err(e) = self.order.read_pages(page, pages, &mut window.bytes) {
            // Nothing of an unchecked page stays to be found.
            window.bytes.clear();
            return Err(e);
        }
        Ok(n)
    }
}

/// Value used for ordering one stored document by `field`.
pub(crate) fn field_value(
    fields: &std::collections::BTreeMap<String, serde_json::Value>,
    field: &str,
) -> i64 {
    fields
        .get(field)
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(i64::MIN)
}

/// Value used for ordering one stored document by mtime.
pub(crate) fn document_mtime(
    fields: &std::collections::BTreeMap<String, serde_json::Value>,
) -> i64 {
    field_value(fields, "mtime")
}

impl OrderIndex {
    /// SWORD001 (mtime). Header and binding only; the columns are read and
    /// checked on first use.
    pub(crate) fn load(path: &Path, binding: Binding) -> Result<Self> {
        Self::load_named(path, binding, None)
    }

    /// The file at `path`, which did not load, is damaged (`damaged_cache`).
    pub(crate) fn damaged_file(path: &Path, binding: Binding) -> bool {
        super::damaged_cache(path, MAGIC, VERSION, HEADER as usize, binding)
    }

    /// SWSRT001 for `field`.
    pub(crate) fn load_field(path: &Path, binding: Binding, field: &str) -> Result<Self> {
        Self::load_named(path, binding, Some(field))
    }

    fn load_named(path: &Path, binding: Binding, field: Option<&str>) -> Result<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut h = [0u8; HEADER as usize];
        if size < HEADER {
            return Err(Error::Corrupt("order cache length".into()));
        }
        read_at(&file, 0, &mut h)?;
        let magic = if field.is_some() { FIELD_MAGIC } else { MAGIC };
        if &h[..8] != magic || u32_at(&h, 8) != VERSION || crc(&h[..92]) != u32_at(&h, 92) {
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
        let name_len = u64::from(u32_at(&h, 68));
        match field {
            None if name_len != 0 => {
                return Err(Error::Corrupt("order cache field name".into()));
            }
            None => {}
            Some(field) => {
                if name_len != field.len() as u64 || size < HEADER + name_len {
                    return Err(Error::Corrupt("order cache field name".into()));
                }
                let mut name = vec![0u8; name_len as usize];
                read_at(&file, HEADER, &mut name)?;
                if crc(&name) != u32_at(&h, 72) || name != field.as_bytes() {
                    return Err(Error::Corrupt("order cache field name".into()));
                }
            }
        }
        let live = u64_at(&h, 56);
        if live > found.slots || size != HEADER + name_len + found.slots * 8 + live * 4 {
            return Err(Error::Corrupt("order cache section bounds".into()));
        }
        Ok(Self {
            file: Some(super::handles::RunFile::new(path, file)?),
            name_len,
            slots: found.slots,
            live,
            data_crc: u32_at(&h, 64),
            columns: None,
            checked: std::sync::OnceLock::new(),
            held: std::sync::OnceLock::new(),
            damaged: false.into(),
            bytes: size,
        })
    }

    /// mtime columns from values its writer already holds: `values` per
    /// slot (`i64::MIN` when missing), `live` the live slots in any order.
    /// Nothing is written; a reopen leaves the run to maintenance, which
    /// writes the file as for any run without one.
    pub(crate) fn from_columns(values: Vec<i64>, mut live: Vec<u32>) -> Self {
        sort_live(&values, &mut live);
        Self {
            file: None,
            name_len: 0,
            slots: values.len() as u64,
            live: live.len() as u64,
            data_crc: 0,
            // No file yet (`written` sets its size).
            bytes: 0,
            columns: Some(Columns {
                values,
                order: live,
            }),
            checked: std::sync::OnceLock::new(),
            held: std::sync::OnceLock::new(),
            damaged: false.into(),
        }
    }

    /// `from_columns` from each slot's mtime, `None` for a deleted slot.
    pub(crate) fn from_slots(slots: impl IntoIterator<Item = Option<i64>>) -> Self {
        let mut values = Vec::new();
        let mut live = Vec::new();
        for (slot, mtime) in slots.into_iter().enumerate() {
            values.push(mtime.unwrap_or(i64::MIN));
            if mtime.is_some() {
                live.push(slot as u32);
            }
        }
        Self::from_columns(values, live)
    }

    pub(crate) fn live(&self) -> u64 {
        self.live
    }

    /// Columns built in memory, with no file behind them yet.
    pub(crate) fn memory_columns(&self) -> Option<&Columns> {
        self.columns.as_ref()
    }

    fn data_len(&self) -> u64 {
        self.slots * 8 + self.live * 4
    }

    /// The file's data checksum, streamed once for this handle; the columns
    /// are not kept.
    pub(crate) fn check(&self) -> Result<()> {
        if self.columns.is_none() && self.checked.get().is_none() {
            let _ = self.checked.set(self.pass()?);
        }
        Ok(())
    }

    /// The same check again, whatever an earlier one found.
    pub(crate) fn verify(&self) -> Result<()> {
        if self.columns.is_none() {
            let checked = self.pass()?;
            let _ = self.checked.set(checked);
        }
        Ok(())
    }

    fn pass(&self) -> Result<Checked> {
        let Some(file) = &self.file else {
            return Err(Error::Corrupt("order columns missing".into()));
        };
        let (len, values) = (self.data_len(), self.slots * 8);
        let mut checked = Checked {
            pages: Vec::with_capacity(len.div_ceil(PAGE as u64) as usize),
            present: 0,
        };
        let (mut at, mut state) = (0, !0);
        let mut chunk = vec![0u8; len.min(256 * 1024) as usize];
        while at < len {
            let n = (len - at).min(chunk.len() as u64) as usize;
            let bytes = &mut chunk[..n];
            read_at(file, HEADER + self.name_len + at, bytes)?;
            state = crate::format::crc_extend(state, bytes);
            checked.pages.extend(bytes.chunks(PAGE).map(crc));
            let part = &bytes[..values.saturating_sub(at).min(n as u64) as usize];
            let present = part.as_chunks::<8>().0.iter();
            checked.present += present
                .filter(|v| i64::from_le_bytes(**v) != i64::MIN)
                .count() as u64;
            at += n as u64;
        }
        if !state != self.data_crc || checked.present > self.live {
            return Err(Error::Corrupt("order cache checksum mismatch".into()));
        }
        Ok(checked)
    }

    /// Up to `pages` pages from `page`, each checked.
    fn read_pages(&self, page: u64, pages: usize, bytes: &mut Vec<u8>) -> Result<()> {
        let (Some(file), Some(checked)) = (&self.file, self.checked.get()) else {
            return Err(Error::Corrupt("order columns missing".into()));
        };
        let expected = checked.pages.get(page as usize..).unwrap_or_default();
        if expected.is_empty() {
            return Err(Error::Corrupt("order cache position".into()));
        }
        let at = page * PAGE as u64;
        bytes.resize(
            (self.data_len() - at).min((pages * PAGE) as u64) as usize,
            0,
        );
        read_at(file, HEADER + self.name_len + at, bytes)?;
        if bytes.chunks(PAGE).zip(expected).any(|(b, &e)| crc(b) != e) {
            self.damaged
                .store(true, std::sync::atomic::Ordering::Release);
            return Err(Error::Corrupt("order cache page changed".into()));
        }
        Ok(())
    }

    /// Whether a reader found the file changed after its check.
    pub(crate) fn is_damaged(&self) -> bool {
        self.damaged.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Keeps the values of a small file, checked like every other read.
    fn hold(&self) -> Result<()> {
        if self.columns.is_some() || self.slots > HELD_SLOTS || self.held.get().is_some() {
            return Ok(());
        }
        let Some(mut held) = Held::reserve(self.slots as usize) else {
            return Ok(());
        };
        let mut bytes = Vec::new();
        let pages = (self.slots * 8).div_ceil(PAGE as u64);
        for page in (0..pages).step_by(AHEAD) {
            self.read_pages(page, AHEAD, &mut bytes)?;
            let values = held.0[page as usize * PAGE / 8..].iter_mut();
            for (value, b) in values.zip(bytes.as_chunks::<8>().0) {
                *value = i64::from_le_bytes(*b);
            }
        }
        let _ = self.held.set(held);
        Ok(())
    }

    /// The columns, after the whole file was checked once.
    pub(crate) fn reader(&self) -> Result<Reader<&Self>> {
        Self::reader_of(self)
    }
    /// The same for a caller that borrows nothing.
    pub(crate) fn shared_reader(
        this: &std::sync::Arc<Self>,
    ) -> Result<Reader<std::sync::Arc<Self>>> {
        Self::reader_of(this.clone())
    }
    fn reader_of<O: std::ops::Deref<Target = Self>>(order: O) -> Result<Reader<O>> {
        order.check()?;
        order.hold()?;
        Ok(Reader {
            order,
            windows: Vec::new(),
            last: 0,
            clock: 0,
            loads: 0,
        })
    }
    /// Whether `reader` needs no pass over the file first.
    pub(crate) fn is_checked(&self) -> bool {
        self.columns.is_some() || self.checked.get().is_some()
    }
}

/// Keeps values out of memory while it lives.
#[cfg(test)]
pub(crate) fn without_held_values() -> impl Drop {
    struct Room(#[allow(dead_code)] Vec<Held>);
    impl Drop for Room {
        fn drop(&mut self) {}
    }
    Room(Held::all_room())
}

/// Live slots `value DESC, slot ASC`.
fn sort_live(values: &[i64], live: &mut [u32]) {
    live.sort_by(|&a, &b| values[b as usize].cmp(&values[a as usize]).then(a.cmp(&b)));
}

/// Build the mtime cache from the run's checked documents and publish it.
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
        mtime[id as usize] = document_mtime(&index.read_fields(id)?);
        live.push(id);
    }
    write(path, binding, mtime, live)
}

/// Build SWSRT001 caches for several fields with one read of each document.
pub(crate) fn build_fields(
    index: &DiskIndex,
    binding: Binding,
    fields: &[(String, std::path::PathBuf)],
) -> Result<u64> {
    if binding.slots != index.len() as u64 {
        return Err(Error::Invalid("order cache slot binding".into()));
    }
    let mut values = vec![vec![i64::MIN; index.len()]; fields.len()];
    let mut live = Vec::new();
    for id in 0..index.len() as u32 {
        if index.deleted(id) {
            continue;
        }
        let document_fields = index.read_fields(id)?;
        for (n, (field, _)) in fields.iter().enumerate() {
            values[n][id as usize] = field_value(&document_fields, field);
        }
        live.push(id);
    }
    let mut bytes = 0;
    for ((field, path), values) in fields.iter().zip(values) {
        bytes += write_field(path, binding, field, values, live.clone())?;
    }
    Ok(bytes)
}

/// Publish an mtime cache from a per-slot column and the live slots in slot
/// order, collected by a pass that already reads each document.
pub(crate) fn write(path: &Path, binding: Binding, mtime: Vec<i64>, live: Vec<u32>) -> Result<u64> {
    write_named(path, binding, None, mtime, live)
}

/// Publish the SWSRT001 cache of `field`.
pub(crate) fn write_field(
    path: &Path,
    binding: Binding,
    field: &str,
    values: Vec<i64>,
    live: Vec<u32>,
) -> Result<u64> {
    if field.is_empty() || field.len() > MAX_FIELD {
        return Err(Error::Invalid("sort field name".into()));
    }
    write_named(path, binding, Some(field), values, live)
}

fn write_named(
    path: &Path,
    binding: Binding,
    field: Option<&str>,
    values: Vec<i64>,
    mut live: Vec<u32>,
) -> Result<u64> {
    if binding.slots != values.len() as u64 {
        return Err(Error::Invalid("order cache slot binding".into()));
    }
    sort_live(&values, &mut live);
    let name = field.map_or(&[][..], str::as_bytes);
    let mut data = Vec::with_capacity(values.len() * 8 + live.len() * 4);
    for m in &values {
        data.extend_from_slice(&m.to_le_bytes());
    }
    for s in &live {
        data.extend_from_slice(&s.to_le_bytes());
    }
    let mut h = [0u8; HEADER as usize];
    h[..8].copy_from_slice(if field.is_some() { FIELD_MAGIC } else { MAGIC });
    h[8..12].copy_from_slice(&VERSION.to_le_bytes());
    h[16..24].copy_from_slice(&binding.run.to_le_bytes());
    h[24..32].copy_from_slice(&binding.end.to_le_bytes());
    h[32..36].copy_from_slice(&binding.checksum.to_le_bytes());
    h[40..48].copy_from_slice(&binding.sequence.to_le_bytes());
    h[48..56].copy_from_slice(&binding.slots.to_le_bytes());
    h[56..64].copy_from_slice(&(live.len() as u64).to_le_bytes());
    h[64..68].copy_from_slice(&crc(&data).to_le_bytes());
    if field.is_some() {
        h[68..72].copy_from_slice(&(name.len() as u32).to_le_bytes());
        h[72..76].copy_from_slice(&crc(name).to_le_bytes());
    }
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
        let mut output = crate::durable::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        output.write_all(&h)?;
        output.write_all(name)?;
        output.write_all(&data)?;
        crate::durable::sync(&output)?;
        drop(output);
        #[cfg(test)]
        if let Some(marker) = std::env::var_os("FDB_TEST_ORDER_MARKER") {
            std::fs::write(marker, "temporary")?;
            loop {
                std::thread::park();
            }
        }
        crate::durable::rename(&temporary, path)?;
        crate::manifest::sync_dir(path.parent().unwrap_or(Path::new(".")))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result?;
    Ok(HEADER + name.len() as u64 + data.len() as u64)
}

#[cfg(test)]
mod tests {
    use crate::{Database, Document, Guard, Key, Mutation, Query, Sort, SortOrder};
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
        q.sort = Sort::field("mtime", SortOrder::Desc);
        db.search(&q)
            .unwrap()
            .hits
            .into_iter()
            .map(|d| d.key.id)
            .collect()
    }

    #[test]
    #[ignore = "subprocess helper, started by process_kill_during_build"]
    fn build_child() {
        let path = std::env::var_os("FDB_TEST_ORDER_ROOT").unwrap();
        let mut db = Database::open(path).unwrap();
        db.wait_for_derived_indexes().unwrap();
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
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        assert!(db.order_index_bytes() > 0, "rebuilt after the kill");
        assert_eq!(newest(&db), vec!["b", "a", "c"]);
        drop(db);
        let db = Database::open(&dir).unwrap();
        assert!(db.order_index_bytes() > 0);
        assert_eq!(newest(&db), vec!["b", "a", "c"]);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod field_kill_tests {
    use crate::{Database, Document, Guard, Key, Mutation, Options, Query, Sort, SortOrder};
    use std::collections::BTreeMap;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn put(id: &str, size: i64) -> Mutation {
        Mutation::Put {
            document: Document {
                key: Key::new("shared", "files", id),
                title: String::new(),
                text: "dosya".into(),
                fields: BTreeMap::from([("size".into(), size.into())]),
                links: vec![],
            },
            guard: Guard::Any,
        }
    }
    fn largest(db: &Database) -> Vec<String> {
        let mut q = Query::new("shared");
        q.collection = Some("files".into());
        q.limit = 10;
        q.sort = Sort::field("size", SortOrder::Desc);
        db.search(&q)
            .unwrap()
            .hits
            .into_iter()
            .map(|d| d.key.id)
            .collect()
    }
    /// Only the field cache is written, so the marker stops in its write.
    fn open(dir: &std::path::Path) -> Database {
        open_with(dir, &["size"])
    }
    fn open_with(dir: &std::path::Path, fields: &[&str]) -> Database {
        Database::open_with_options(
            dir,
            Options {
                sorted_fields: fields.iter().map(|f| f.to_string()).collect(),
                ..Default::default()
            },
        )
        .unwrap()
    }

    #[test]
    #[ignore = "subprocess helper, started by process_kill_during_field_cache_build"]
    fn field_build_child() {
        let path = std::env::var_os("FDB_TEST_ORDER_ROOT").unwrap();
        let mut db = open(std::path::Path::new(&path));
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        unreachable!("the parent kills this process before publication");
    }

    #[test]
    fn process_kill_during_field_cache_build_keeps_results_and_cleans_scratch() {
        let dir = std::env::temp_dir().join(format!("siftwake-field-kill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            // No listed field: the child builds the field cache.
            let mut db = open_with(&dir, &[]);
            db.commit(vec![put("a", 5), put("b", 9), put("c", 5), put("d", -1)])
                .unwrap();
            db.flush().unwrap();
            db.maintain_idle().unwrap();
            db.wait_for_derived_indexes().unwrap();
        }
        let marker = dir.join("stage.marker");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "segment::order::field_kill_tests::field_build_child",
                "--ignored",
            ])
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
        assert!(!names().iter().any(|n| n.contains(".sort-")));
        let mut db = open(&dir);
        assert!(
            !names().iter().any(|n| n.contains(".build-")),
            "open removes scratch"
        );
        assert_eq!(largest(&db), vec!["b", "a", "c", "d"]);
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        assert!(
            names().iter().any(|n| n.contains(".sort-")),
            "rebuilt after the kill"
        );
        assert_eq!(largest(&db), vec!["b", "a", "c", "d"]);
        assert!(db.sorted_index_bytes() > 0);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn put2(id: &str, size: i64, rank: i64) -> Mutation {
        let mut m = put(id, size);
        if let Mutation::Put { document, .. } = &mut m {
            document.fields.insert("rank".into(), rank.into());
        }
        m
    }
    fn by(db: &Database, field: &str) -> crate::Result<Vec<String>> {
        let mut q = Query::new("shared");
        q.collection = Some("files".into());
        q.limit = 10;
        q.sort = Sort::field(field, SortOrder::Desc);
        Ok(db.search(&q)?.hits.into_iter().map(|d| d.key.id).collect())
    }

    #[test]
    #[ignore = "subprocess helper, started by process_kill_during_unlisted_cache_removal"]
    fn removal_child() {
        let path = std::env::var_os("FDB_TEST_ORDER_ROOT").unwrap();
        let db = open_with(std::path::Path::new(&path), &["rank"]);
        db.remove_unlisted_order_caches().unwrap();
        unreachable!("the parent kills this process after the first removal");
    }

    /// A field leaves `Options::sorted_fields`; the process dies after the
    /// first of its cache files is removed. The files left behind are never
    /// used for the unlisted field and the next maintenance removes them.
    #[test]
    fn process_kill_during_unlisted_cache_removal_keeps_listed_caches() {
        let dir = std::env::temp_dir().join(format!("siftwake-unlist-kill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sort_files = |dir: &std::path::Path| -> Vec<String> {
            std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .filter(|n| n.contains(".sort-"))
                .collect()
        };
        let size_suffix = super::field_suffix("size");
        let rank_suffix = super::field_suffix("rank");
        {
            // Two runs, no maintenance: caches built per run, no merge.
            let mut db = open_with(&dir, &["size", "rank"]);
            db.commit(vec![put2("a", 5, 1), put2("b", 9, 3)]).unwrap();
            db.flush().unwrap();
            db.commit(vec![put2("c", 7, 2), put2("d", -1, 4)]).unwrap();
            db.flush().unwrap();
            db.wait_for_derived_indexes().unwrap();
            assert_eq!(by(&db, "size").unwrap(), vec!["b", "c", "a", "d"]);
        }
        let count = |suffix: &str| {
            sort_files(&dir)
                .iter()
                .filter(|n| n.ends_with(suffix))
                .count()
        };
        assert_eq!((count(&size_suffix), count(&rank_suffix)), (2, 2));
        let marker = dir.join("stage.marker");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "segment::order::field_kill_tests::removal_child",
                "--ignored",
            ])
            .env("FDB_TEST_ORDER_ROOT", &dir)
            .env("FDB_TEST_REMOVAL_MARKER", &marker)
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
        assert_eq!(
            (count(&size_suffix), count(&rank_suffix)),
            (1, 2),
            "killed after one removal"
        );
        let mut db = open_with(&dir, &["rank"]);
        assert!(matches!(by(&db, "size"), Err(crate::Error::Invalid(_))));
        assert_eq!(by(&db, "rank").unwrap(), vec!["d", "b", "c", "a"]);
        db.maintain_idle().unwrap();
        db.wait_for_derived_indexes().unwrap();
        assert_eq!(count(&size_suffix), 0, "maintenance finishes the removal");
        assert!(count(&rank_suffix) > 0, "listed caches stay");
        assert_eq!(by(&db, "rank").unwrap(), vec!["d", "b", "c", "a"]);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
