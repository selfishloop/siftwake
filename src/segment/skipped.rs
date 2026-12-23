//! Documents of one run handle that a read found damaged: their bytes do not
//! match the checksum. Searches leave them out from then on.
use super::DiskIndex;
use crate::{CancelToken, Error, Result};
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Default)]
pub(crate) struct Skipped {
    /// The length of `slots`, read by every search.
    count: AtomicU32,
    slots: Mutex<BTreeSet<u32>>,
}
impl Skipped {
    fn add(&self, slot: u32) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        slots.insert(slot);
        self.count.store(slots.len() as u32, Ordering::Release);
    }
    pub(crate) fn count(&self) -> u32 {
        self.count.load(Ordering::Acquire)
    }
    pub(crate) fn slots(&self) -> Vec<u32> {
        if self.count() == 0 {
            return Vec::new();
        }
        let slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        slots.iter().copied().collect()
    }
}

impl DiskIndex {
    /// The error of a payload that does not match its record's CRC. The
    /// document is left out of later searches.
    #[cold]
    pub(super) fn damaged_document(&self, id: u32) -> Error {
        self.skipped.add(id);
        Error::Damaged(match self.key(id) {
            Ok(key) => format!("document {}/{}/{}", key.scope, key.collection, key.id),
            Err(_) => "document".into(),
        })
    }
    /// Reads the documents within `radius` slots of the ones known damaged,
    /// so damage that reaches many is found in a few steps.
    pub(crate) fn look_around(&self, radius: u32, token: Option<&CancelToken>) -> Result<()> {
        let mut next = 0;
        for slot in self.skipped.slots() {
            let end = slot.saturating_add(radius).min(self.len() as u32 - 1);
            for near in slot.saturating_sub(radius).max(next)..=end {
                crate::cancel::check(token)?;
                if near == slot || self.deleted(near) {
                    continue;
                }
                match self.copy_stored_payload(near, &mut |_| Ok(())) {
                    Ok(()) | Err(Error::Damaged(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            next = end + 1;
        }
        Ok(())
    }
}
