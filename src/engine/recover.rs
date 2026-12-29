//! Recovery: the sound documents of a damaged database, written to a new
//! folder. The damaged folder is only read.
//!
//! Every run is taken over with its ID, order and document versions. A sound
//! source is copied as it is. From a damaged one each document is checked on
//! its own, and a deletion takes the place of a damaged one: without it an
//! older version would come back as if it were current.
use super::target::{Copy, Target};
use super::*;
use crate::CancelToken;
use crate::cancel;
use crate::format::Copied;
use crate::format::scan::{Scan, scan};

/// Lost documents listed by name; beyond this they are only counted.
const LISTED: usize = 10_000;

/// What `recover` saved and what it could not.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct RecoverReport {
    /// Documents in the new folder.
    pub documents: u64,
    /// Documents that were current and are damaged; `lost` names the first
    /// 10,000.
    pub lost_documents: u64,
    pub lost: Vec<Key>,
    /// Damaged places whose documents cannot be named for certain, because the
    /// index that names them is damaged as well. Then documents may be missing
    /// that `lost` does not name, and an older version of one, or one deleted
    /// there, can be in the new folder.
    pub unnamed_damage: u32,
    /// The list of current files was damaged: every source file found was
    /// used. Documents deleted or replaced shortly before can be back.
    pub publication_lost: bool,
    pub bytes: u64,
}
impl RecoverReport {
    /// Nothing was lost.
    pub fn is_complete(&self) -> bool {
        self.lost_documents == 0 && self.unnamed_damage == 0 && !self.publication_lost
    }
}

/// One entry of a damaged source.
struct Entry {
    offset: u64,
    len: u32,
    /// CRC of the payload; None when its whole frame was checked.
    checksum: Option<u32>,
    deleted: bool,
    lost: bool,
}
type Entries = BTreeMap<Key, Entry>;

struct Recovery<'a> {
    from: PathBuf,
    target: Target,
    token: Option<&'a CancelToken>,
    report: RecoverReport,
    /// Lost documents with the position of their run in the new folder.
    lost: Vec<(usize, Key)>,
}

/// Write the sound documents of the database in `from` to `to`, a missing or
/// empty folder that then opens as a database. `from` must not be open and is
/// not changed. Works when `from` itself no longer opens. After an error the
/// new files are removed.
pub fn recover(
    from: impl AsRef<Path>,
    to: impl AsRef<Path>,
    cancel: Option<&CancelToken>,
) -> Result<RecoverReport> {
    let from = from.as_ref().canonicalize()?;
    // Hold the database's lock if it has one; a copied folder may not.
    let _lock = match File::open(from.join("LOCK")) {
        Ok(lock) => {
            lock.try_lock().map_err(|e| match e {
                std::fs::TryLockError::WouldBlock => Error::Locked,
                std::fs::TryLockError::Error(e) => Error::Io(e),
            })?;
            Some(super::DirLock(lock))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let (latest, maximum) = manifest::inventory(&from)?;
    if maximum == 0 {
        return Err(Error::Invalid("the folder holds no database".into()));
    }
    let publication = match latest.map(|id| manifest::read(&from, id)) {
        Some(Ok(Publication::Current(m))) => Some(m),
        Some(Ok(Publication::Legacy { .. })) => {
            return Err(Error::Invalid(
                "recovery does not read databases written before 0.3".into(),
            ));
        }
        Some(Err(e @ Error::FormatTooNew(_))) => return Err(e),
        Some(Err(_)) | None => None,
    };
    let mut recovery = Recovery {
        target: Target::new(&from, to.as_ref())?,
        from,
        token: cancel,
        report: RecoverReport::default(),
        lost: Vec::new(),
    };
    let (sources, log) = match publication {
        Some(m) => {
            let sources = m.runs.into_iter().map(|s| (s, true)).collect();
            (sources, Some(m.active))
        }
        None => {
            recovery.report.publication_lost = true;
            recovery.found_sources()?
        }
    };
    recovery.run(sources, log, maximum)
}

type Sources = Vec<(Source, bool)>;

fn extension(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, extension)| extension)
}
/// Whether files with this extension hold documents.
fn documents(extension: &str) -> bool {
    [manifest::EXTENSION, manifest::OLD_EXTENSION].contains(&extension)
}

impl Recovery<'_> {
    /// The source files in the folder, oldest first, without a publication
    /// that lists them; false: checksum and count are unknown.
    fn found_sources(&self) -> Result<(Sources, Option<Active>)> {
        let mut sources = Vec::new();
        let mut log = None;
        for entry in fs::read_dir(&self.from)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some((kind, id, extension)) = crate::reclaim::owned(&name) else {
                continue;
            };
            if !documents(extension) {
                continue;
            }
            let fdb = extension == manifest::OLD_EXTENSION;
            if kind == Kind::Legacy {
                log = log.max(Some((id, fdb)));
                continue;
            }
            let end = entry.metadata()?.len();
            let mut file = File::open(entry.path())?;
            let sequence = scan(&mut file, end, false)?.sequence.unwrap_or_default();
            sources.push((
                Source {
                    kind,
                    id,
                    end,
                    checksum: 0,
                    sequence,
                    keys: 0,
                    fdb,
                },
                false,
            ));
        }
        sources.sort_by_key(|(s, _)| (s.sequence, s.id));
        let log = log.map(|(id, fdb)| Active {
            id,
            end: 0,
            sequence: 0,
            fdb,
        });
        Ok((sources, log))
    }

    fn run(mut self, sources: Sources, log: Option<Active>, maximum: u64) -> Result<RecoverReport> {
        let next = maximum
            .checked_add(1)
            .filter(|id| *id <= u64::MAX - 16)
            .ok_or_else(|| Error::Invalid("generation overflow".into()))?;
        let mut runs: Vec<Source> = Vec::new();
        for (source, listed) in sources {
            if let Some(source) = self.source(source, listed, runs.len())? {
                runs.push(source);
            }
        }
        let mut sequence = runs.iter().map(|s| s.sequence).max().unwrap_or_default();
        if let Some(log) = log {
            sequence = sequence.max(log.sequence);
            if let Some(source) = self.log(&log, next, runs.len(), &mut sequence)? {
                runs.push(source);
            }
        }
        let (_, active) = manifest::new_active(&self.target.dir, next + 1, sequence)?;
        self.target.publish(
            next + 2,
            &Manifest {
                version: manifest::VERSION,
                runs,
                active,
            },
        )?;
        // Checks every new source and builds the indexes.
        let db = Database::open(&self.target.dir)?;
        self.report.documents = db.count as u64;
        for (run, key) in std::mem::take(&mut self.lost) {
            // Replaced or deleted later: nothing current was lost.
            if db.hidden(run, &key) {
                continue;
            }
            self.report.lost_documents += 1;
            if self.report.lost.len() < LISTED {
                self.report.lost.push(key);
            }
        }
        drop(db);
        self.report.bytes = self.target.finish()?;
        Ok(std::mem::take(&mut self.report))
    }

    /// One run in the new folder, at position `at`; None when nothing of it
    /// is left.
    fn source(&mut self, source: Source, listed: bool, at: usize) -> Result<Option<Source>> {
        if source.kind == Kind::Legacy {
            return Err(Error::Invalid(
                "recovery does not read sources written before 0.3".into(),
            ));
        }
        let from = source.file(&self.from);
        let to = source.file(&self.target.dir);
        if listed {
            let copied = self.target.copy(&from, &to, source.end, self.token)?;
            if matches!(copied, Copy::Done(checksum) if checksum == source.checksum) {
                return Ok(Some(source));
            }
            match fs::remove_file(&to) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        let mut file = File::open(&from).ok();
        let (entries, dictionary) = match self.indexed(&source, listed) {
            Some(entries) => {
                let places = entries.values().map(|e| (e.offset, e.len, e.checksum));
                let dictionary = self.dictionary(file.as_ref(), places);
                (entries, dictionary)
            }
            None => {
                let Some(file) = &mut file else {
                    self.report.unnamed_damage += 1;
                    return Ok(None);
                };
                let found = scan(file, source.end, false)?;
                let places = found.found.iter().filter(|f| f.sound);
                let places = places.map(|f| (f.offset, f.len, None));
                let dictionary = self.dictionary(Some(file), places);
                (self.named(file, found, dictionary.as_ref()), dictionary)
            }
        };
        self.write((source.id, source.sequence), at, file, entries, dictionary)
    }

    /// The dictionary the payloads at `places` need: the source's own, or the
    /// same one from another source. The runs of a database share one.
    fn dictionary(
        &self,
        file: Option<&File>,
        mut places: impl Iterator<Item = (u64, u32, Option<u32>)>,
    ) -> Option<crate::payload::Dict> {
        let file = file?;
        // A payload that names a dictionary tells which one this source had.
        let named = places.find_map(|(offset, len, checksum)| {
            let bytes = payload(file, offset, len, checksum).ok()?;
            crate::payload::names_dictionary(&bytes, None).map(|_| bytes)
        })?;
        let needed = |d: &crate::payload::Dict| {
            crate::payload::names_dictionary(&named, Some(d)) == Some(true)
        };
        let own = format::salvaged_dictionary(file);
        if own.as_ref().is_some_and(needed) {
            return own;
        }
        (fs::read_dir(&self.from).into_iter().flatten().flatten())
            .filter(|e| documents(extension(&e.file_name().to_string_lossy())))
            .filter_map(|e| format::salvaged_dictionary(&File::open(e.path()).ok()?))
            .find(needed)
    }

    /// The entries the run's own index names, if it is sound. It is opened as
    /// a copy: an open may add files beside it.
    fn indexed(&self, source: &Source, listed: bool) -> Option<Entries> {
        let target = source.path(&self.target.dir, "idx");
        let read = || -> Result<Entries> {
            for suffix in ["idx", "records04.idx"] {
                let from = source.path(&self.from, suffix);
                let to = source.path(&self.target.dir, suffix);
                match fs::copy(&from, &to) {
                    Err(e) if suffix == "idx" || e.kind() != std::io::ErrorKind::NotFound => {
                        return Err(e.into());
                    }
                    _ => {}
                }
            }
            let binding = listed.then_some((source.end, source.checksum));
            let mut index = DiskIndex::open_existing(&target, binding)?;
            index.enable_paging(&target)?;
            if index.sequence != source.sequence || (listed && index.len() != source.keys) {
                return Err(Error::Corrupt("index of another source".into()));
            }
            if !index.references_source() {
                return Err(Error::Corrupt("index without source references".into()));
            }
            let mut entries = Entries::new();
            for slot in 0..index.len() as u32 {
                let stored = index.stored(slot)?;
                entries.insert(
                    stored.key,
                    Entry {
                        offset: stored.offset,
                        len: stored.len,
                        checksum: Some(stored.checksum),
                        deleted: stored.deleted,
                        lost: false,
                    },
                );
            }
            Ok(entries)
        };
        let entries = read().ok();
        for entry in fs::read_dir(&self.target.dir)
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name();
            if !documents(extension(&name.to_string_lossy())) {
                let _ = fs::remove_file(entry.path());
            }
        }
        entries
    }

    /// The entries a scan found, the newest of each key.
    fn named(
        &mut self,
        file: &File,
        found: Scan,
        dictionary: Option<&crate::payload::Dict>,
    ) -> Entries {
        self.report.unnamed_damage += found.lost_places;
        // The names in a damaged frame are a guess: the damage can be in one.
        if found.found.iter().any(|entry| !entry.sound) {
            self.report.unnamed_damage += 1;
        }
        let mut entries = Entries::new();
        for entry in found.found {
            let key = payload(file, entry.offset, entry.len, None).and_then(|bytes| {
                if entry.tag == 0 {
                    return Ok(crate::payload::decode_with(&bytes, dictionary)?
                        .document
                        .key);
                }
                match crate::binary_batch::decode_entry(1, &bytes)? {
                    Change::Delete { key } => Ok(key),
                    Change::Put { .. } => unreachable!("tag 1 is a deletion"),
                }
            });
            match key {
                Ok(key) if validate_key(&key).is_ok() => {
                    let deleted = entry.tag == 1;
                    entries.insert(
                        key,
                        Entry {
                            offset: entry.offset,
                            len: entry.len,
                            checksum: None,
                            deleted,
                            lost: !entry.sound,
                        },
                    );
                }
                _ => self.report.unnamed_damage += 1,
            }
        }
        entries
    }

    /// Writes `entries` as a run, with deletions for the lost ones.
    fn write(
        &mut self,
        (id, sequence): (u64, u64),
        at: usize,
        file: Option<File>,
        entries: Entries,
        dictionary: Option<crate::payload::Dict>,
    ) -> Result<Option<Source>> {
        let keys = entries.len();
        if keys == 0 {
            return Ok(None);
        }
        let (token, lost) = (self.token, &mut self.lost);
        let changes = entries.into_iter().map(|(key, entry)| {
            cancel::check(token)?;
            if entry.deleted && entry.lost {
                lost.push((at, key.clone()));
            } else if !entry.deleted {
                let sound = (file.as_ref())
                    .filter(|_| !entry.lost)
                    .and_then(|f| payload(f, entry.offset, entry.len, entry.checksum).ok())
                    .filter(|bytes| {
                        crate::payload::decode_with(bytes, dictionary.as_ref()).is_ok_and(|d| {
                            d.document.key == key
                                && (1..=sequence).contains(&d.version)
                                && validate_doc(&d.document).is_ok()
                        })
                    });
                if let Some(bytes) = sound {
                    // Payloads of a release before 0.4.1 become current ones.
                    let dict = dictionary.as_ref();
                    let recoded = crate::payload::recode(&bytes, dict, dict)?;
                    return Ok(Copied::Put(recoded.unwrap_or(bytes)));
                }
                lost.push((at, key.clone()));
            }
            Ok(Copied::Delete(Change::Delete { key }))
        });
        let mut source = write_source(
            &self.target.dir,
            id,
            sequence,
            dictionary.as_ref(),
            changes,
            |_, _, _| Ok(()),
        )?;
        source.keys = keys;
        Ok(Some(source))
    }

    /// The commits of the active log, if it holds any, as run `id`.
    fn log(
        &mut self,
        log: &Active,
        id: u64,
        at: usize,
        sequence: &mut u64,
    ) -> Result<Option<Source>> {
        let path = log.file(&self.from);
        let Ok(mut file) = File::open(&path) else {
            self.report.unnamed_damage += 1;
            return Ok(None);
        };
        let end = file.metadata()?.len();
        let mut found = scan(&mut file, end, true)?;
        found.found.retain(|entry| !entry.checkpoint);
        *sequence = found.sequence.max(Some(*sequence)).unwrap_or_default();
        let entries = self.named(&file, found, None);
        self.write((id, *sequence), at, Some(file), entries, None)
    }
}

/// `len` bytes of `file`, compared with their CRC if it is known.
fn payload(file: &File, offset: u64, len: u32, checksum: Option<u32>) -> Result<Vec<u8>> {
    if len as usize > format::MAX_FRAME {
        return Err(Error::Corrupt("payload length".into()));
    }
    let mut bytes = vec![0; len as usize];
    crate::segment::read_at(file, offset, &mut bytes)?;
    if checksum.is_some_and(|checksum| checksum != format::crc(&bytes)) {
        return Err(Error::Corrupt("payload checksum".into()));
    }
    Ok(bytes)
}
