use crate::{Failure, Result, code, key, utf8};
use siftwake::{DocumentRef, Guard, MutationRef};
use std::collections::BTreeMap;

pub(crate) const MAX_RECORDS: u32 = 10_000;
/// Title and text of one document: the engine limit with room for its key
/// and fields.
pub(crate) const MAX_ENTRY_BYTES: usize = siftwake::MAX_DOCUMENT_BYTES - 4096;

pub(crate) fn count(n: u32) -> Result<()> {
    match n {
        0 => Err(Failure::arg("empty batch")),
        n if n > MAX_RECORDS => Err(Failure::new(
            code::LIMIT_EXCEEDED,
            "more than 10000 records",
        )),
        _ => Ok(()),
    }
}

/// A put that borrows the caller's text: the engine writes it from the
/// packet, so the DLL holds no copy of it.
pub(crate) fn put<'a>(
    id: u64,
    mtime: i64,
    size: u64,
    title: &'a str,
    text: &'a str,
) -> MutationRef<'a> {
    MutationRef::Put {
        document: DocumentRef {
            key: key(id),
            title,
            text,
            fields: BTreeMap::from([("mtime".into(), mtime.into()), ("size".into(), size.into())]),
            links: Vec::new(),
        },
        guard: Guard::Any,
    }
}

pub(crate) fn delete(id: u64) -> MutationRef<'static> {
    MutationRef::Delete {
        key: key(id),
        guard: Guard::Any,
    }
}

pub(crate) struct Packet<'a> {
    remaining: &'a [u8],
    pub count: u32,
    pub consumed: u32,
    /// Titles are stored, not only checked.
    titles: bool,
}

impl<'a> Packet<'a> {
    pub fn parse(bytes: &'a [u8], titles: bool) -> Result<Self> {
        let (header, remaining) = bytes
            .split_first_chunk()
            .ok_or_else(|| Failure::arg("batch count missing"))?;
        let n = u32::from_le_bytes(*header);
        count(n)?;
        Ok(Self {
            remaining,
            count: n,
            consumed: 0,
            titles,
        })
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (part, remaining) = self
            .remaining
            .split_at_checked(n)
            .ok_or_else(|| Failure::arg("truncated batch record"))?;
        self.remaining = remaining;
        Ok(part)
    }

    fn number<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().unwrap())
    }

    fn record(&mut self) -> Result<MutationRef<'a>> {
        let id = u64::from_le_bytes(self.number()?);
        let mtime = i64::from_le_bytes(self.number()?);
        let size = u64::from_le_bytes(self.number()?);
        let title_len = u32::from_le_bytes(self.number()?) as usize;
        let text_len = u32::from_le_bytes(self.number()?) as usize;
        check_entry(title_len, text_len)?;
        let title = utf8(self.take(title_len)?)?;
        let text = utf8(self.take(text_len)?)?;
        if self.consumed == self.count && !self.remaining.is_empty() {
            return Err(Failure::arg("trailing bytes in batch"));
        }
        let title = if self.titles { title } else { "" };
        Ok(put(id, mtime, size, title, text))
    }
}

pub(crate) fn check_entry(title_len: usize, text_len: usize) -> Result<()> {
    if title_len.saturating_add(text_len) > MAX_ENTRY_BYTES {
        return Err(Failure::new(
            code::LIMIT_EXCEEDED,
            format!(
                "title and text are {} bytes; the limit is {MAX_ENTRY_BYTES}",
                title_len.saturating_add(text_len)
            ),
        ));
    }
    Ok(())
}

impl<'a> Iterator for Packet<'a> {
    type Item = Result<MutationRef<'a>>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.consumed == self.count {
            return None;
        }
        let index = self.consumed;
        self.consumed += 1;
        Some(self.record().map_err(|error| error.at(index)))
    }
}
