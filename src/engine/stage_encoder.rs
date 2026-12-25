//! Compresses the documents of a large commit on a second thread, while the
//! commit thread validates and stages the next ones.
use super::*;

/// OFF1 bytes handed over at a time.
const BATCH: usize = 256 * 1024;
/// OFF1 bytes handed over and not yet taken back.
const IN_FLIGHT: usize = 2 * 1024 * 1024;

/// Documents as entries: raw going to the thread, stored coming back.
#[derive(Default)]
pub(super) struct Batch {
    /// Going: OFF1 payloads. Coming back: whole entries, as staged.
    pub(super) bytes: Vec<u8>,
    pub(super) entries: Vec<Entry>,
}
pub(super) struct Entry {
    pub(super) key: Key,
    /// Of the payload going, of the whole entry coming back.
    pub(super) len: usize,
    /// CRC of the entry and of its payload; set by the thread.
    pub(super) checksum: u32,
    pub(super) payload: u32,
}

pub(super) struct Encoder {
    batch: Batch,
    /// OFF1 bytes not taken back, the open batch included.
    waiting: usize,
    jobs: Option<std::sync::mpsc::Sender<Batch>>,
    done: std::sync::mpsc::Receiver<Result<(usize, Batch)>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Encoder {
    pub(super) fn start() -> Result<Self> {
        let (jobs, received) = std::sync::mpsc::channel::<Batch>();
        let (finished, done) = std::sync::mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("siftwake-encode".into())
            .spawn(move || {
                for batch in received {
                    let raw = batch.bytes.len();
                    if finished.send(encode(batch).map(|b| (raw, b))).is_err() {
                        return;
                    }
                }
            })?;
        Ok(Self {
            batch: Batch::default(),
            waiting: 0,
            jobs: Some(jobs),
            done,
            handle: Some(handle),
        })
    }

    /// Bytes the documents handed over may still add to the stage: their
    /// stored form is never longer than this.
    pub(super) fn waiting(&self) -> usize {
        self.waiting
    }

    /// Hand over one put.
    pub(super) fn put(&mut self, version: u64, d: crate::DocView<'_>) -> Result<()> {
        let start = self.batch.bytes.len();
        crate::payload::encode_view_into(version, d, &mut self.batch.bytes)?;
        let len = self.batch.bytes.len() - start;
        self.waiting += len + 5;
        self.batch.entries.push(Entry {
            key: d.key.clone(),
            len,
            checksum: 0,
            payload: 0,
        });
        if self.batch.bytes.len() >= BATCH {
            self.send()?;
        }
        Ok(())
    }

    fn send(&mut self) -> Result<()> {
        let batch = std::mem::take(&mut self.batch);
        let sent = self.jobs.as_ref().is_some_and(|j| j.send(batch).is_ok());
        if sent { Ok(()) } else { Err(stopped()) }
    }

    /// The next finished batch. `None` when none is ready and there is room
    /// for more, or, with `all`, when every document has been taken back.
    pub(super) fn take(&mut self, all: bool) -> Result<Option<Batch>> {
        if all && !self.batch.entries.is_empty() {
            self.send()?;
        }
        let batch = if self.waiting == 0 {
            return Ok(None);
        } else if all || self.waiting > IN_FLIGHT {
            self.done.recv().map_err(|_| stopped())?
        } else {
            match self.done.try_recv() {
                Ok(batch) => batch,
                Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(None),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err(stopped()),
            }
        };
        let (raw, batch) = batch?;
        self.waiting -= raw + 5 * batch.entries.len();
        Ok(Some(batch))
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn stopped() -> Error {
    Error::Invalid("document encoder thread stopped".into())
}

/// Every payload as `binary_batch::put_entry` stores it.
fn encode(batch: Batch) -> Result<Batch> {
    let mut out = Vec::with_capacity(batch.bytes.len() + 5 * batch.entries.len());
    let mut entries = batch.entries;
    let mut raw = &batch.bytes[..];
    for entry in &mut entries {
        let (payload, rest) = raw.split_at(entry.len);
        raw = rest;
        let start = out.len();
        crate::binary_batch::put_encoded_entry(payload, &mut out)?;
        entry.len = out.len() - start;
        entry.checksum = format::crc(&out[start..]);
        entry.payload = format::crc(&out[start + 5..]);
    }
    Ok(Batch {
        bytes: out,
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_come_back_as_the_commit_thread_would_store_them() {
        let documents: Vec<crate::Document> = (0..300usize)
            .map(|n| crate::Document {
                key: Key::new("s", "c", &format!("{n:04}")),
                title: format!("title {n}"),
                // Below, inside and far above one batch's share.
                text: "metin parçası ".repeat(n * n % 7000),
                fields: Default::default(),
                links: Default::default(),
            })
            .collect();
        let mut encoder = Encoder::start().unwrap();
        let mut back = Vec::new();
        for d in &documents {
            encoder.put(7, d.view()).unwrap();
            while let Some(batch) = encoder.take(false).unwrap() {
                back.push(batch);
            }
            assert!(encoder.waiting() <= IN_FLIGHT);
        }
        while let Some(batch) = encoder.take(true).unwrap() {
            back.push(batch);
        }
        assert_eq!(encoder.waiting(), 0);
        let mut expected = documents.iter();
        for batch in back {
            let mut at = 0;
            for e in batch.entries {
                let d = expected.next().unwrap();
                let bytes = crate::binary_batch::put_entry(7, d.view()).unwrap();
                assert_eq!(e.key, d.key);
                assert_eq!(&batch.bytes[at..at + e.len], &bytes[..]);
                assert_eq!(e.checksum, format::crc(&bytes));
                assert_eq!(e.payload, format::crc(&bytes[5..]));
                at += e.len;
            }
            assert_eq!(at, batch.bytes.len());
        }
        assert!(expected.next().is_none());
    }
}
