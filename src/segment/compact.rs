//! Default native SEG05 cache and explicit layout conversion. Sources are unchanged.
//! Directory integers are little endian; strings are u32-length UTF-8. No
//! serializer ABI or Rust enum layout is persisted. Flag 1 addresses FDBLOG04.
use super::*;
use std::io::{BufReader, Read};

pub(super) const MAGIC: &[u8; 8] = b"FDBSEG05";
pub(super) const FOOTER: &[u8; 8] = b"FDBEND05";
/// SEG06: the SEG05 layout with packed postings (`packed_postings`); each
/// directory posting entry also stores its encoded byte length.
pub(super) const PACKED_MAGIC: &[u8; 8] = b"FDBSEG06";
pub(super) const PACKED_FOOTER: &[u8; 8] = b"FDBEND06";

/// SEG07: SEG06 whose directory stores only what differs from the entry
/// before. See `write_front_record` and `FrontTerms`.
pub(super) const FRONT_MAGIC: &[u8; 8] = b"FDBSEG07";
pub(super) const FRONT_FOOTER: &[u8; 8] = b"FDBEND07";

/// How a binary index file stores its postings and its directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// SEG05.
    Raw,
    /// SEG06.
    Packed,
    /// SEG07.
    Front,
}
impl Layout {
    pub(super) fn packed(self) -> bool {
        self != Self::Raw
    }
    pub(super) fn footer(self) -> &'static [u8; 8] {
        match self {
            Self::Raw => FOOTER,
            Self::Packed => PACKED_FOOTER,
            Self::Front => FRONT_FOOTER,
        }
    }
}
/// The layout of a SEG05, SEG06 or SEG07 header magic.
pub(super) fn layout(magic: &[u8]) -> Option<Layout> {
    match magic {
        m if m == MAGIC => Some(Layout::Raw),
        m if m == PACKED_MAGIC => Some(Layout::Packed),
        m if m == FRONT_MAGIC => Some(Layout::Front),
        _ => None,
    }
}
pub(super) fn file_layout(file: &impl super::handles::Handle) -> Result<Layout> {
    let mut magic = [0; 8];
    read_at(file, 0, &mut magic)?;
    layout(&magic).ok_or_else(bad)
}
const DIRECTORY: &[u8; 8] = b"FDBDIC01";

fn bad() -> Error {
    Error::Corrupt("SEG05 directory bounds/schema/order".into())
}
pub(super) fn string(output: &mut impl Write, value: &str) -> Result<()> {
    let len = u32::try_from(value.len()).map_err(|_| bad())?;
    output.write_all(&len.to_le_bytes())?;
    output.write_all(value.as_bytes())?;
    Ok(())
}
pub(super) fn key(output: &mut impl Write, value: &Key) -> Result<()> {
    for part in [&value.scope, &value.collection, &value.id] {
        string(output, part)?;
    }
    Ok(())
}
pub(super) fn write_directory_header(
    output: &mut impl Write,
    references: bool,
    records: usize,
    postings: usize,
) -> Result<()> {
    let records = u32::try_from(records).map_err(|_| bad())?;
    let postings = u32::try_from(postings).map_err(|_| bad())?;
    output.write_all(DIRECTORY)?;
    output.write_all(&[u8::from(references)])?;
    output.write_all(&records.to_le_bytes())?;
    output.write_all(&postings.to_le_bytes())?;
    Ok(())
}
pub(super) fn write_record(output: &mut impl Write, r: &Record) -> Result<()> {
    key(output, &r.key)?;
    output.write_all(&r.offset.to_le_bytes())?;
    output.write_all(&r.len.to_le_bytes())?;
    output.write_all(&r.checksum.to_le_bytes())?;
    output.write_all(&r.version.to_le_bytes())?;
    output.write_all(&[u8::from(r.deleted)])?;
    Ok(())
}
/// A SEG07 record: its front-coded key, a byte that tells whether it is a
/// delete, then the version and, for a document, the distance of its payload
/// from the end of the one before, its length and its checksum.
#[derive(Default)]
pub(super) struct FrontRecords {
    front: crate::spool::Front,
    key: Vec<u8>,
    entry: Vec<u8>,
    end: u64,
}
impl FrontRecords {
    pub(super) fn write(&mut self, output: &mut impl Write, r: &Record) -> Result<()> {
        use crate::spool::put_varint;
        self.key.clear();
        key(&mut self.key, &r.key)?;
        self.entry.clear();
        self.front.encode(&self.key, &mut self.entry);
        self.entry.push(u8::from(r.deleted));
        put_varint(&mut self.entry, r.version);
        if !r.deleted {
            put_varint(
                &mut self.entry,
                r.offset.checked_sub(self.end).ok_or_else(bad)?,
            );
            put_varint(&mut self.entry, r.len.into());
            self.entry.extend_from_slice(&r.checksum.to_le_bytes());
            self.end = r.offset.checked_add(r.len.into()).ok_or_else(bad)?;
        }
        output.write_all(&self.entry)?;
        Ok(())
    }
}
/// The terms of a SEG07 directory. A page starts with the offset of its first
/// posting and a whole term, so it decodes on its own; every other entry is
/// its front-coded term, count and encoded length. Postings lie one after
/// the other, so no other offset is stored.
#[derive(Default)]
pub(super) struct FrontTerms {
    front: crate::spool::Front,
    key: Vec<u8>,
    page: PageRule,
}
impl FrontTerms {
    /// The entry of an encoded term, in `out`, and whether it starts a page.
    pub(super) fn encode(&mut self, term: &[u8], p: Posting, out: &mut Vec<u8>) -> bool {
        use crate::spool::put_varint;
        out.clear();
        let starts = self.page.starts();
        if starts {
            self.front = Default::default();
            put_varint(out, p.offset);
        }
        self.key.clear();
        self.key.extend_from_slice(term);
        turn_number(&mut self.key);
        self.front.encode(&self.key, out);
        put_varint(out, p.count.into());
        put_varint(out, p.len.into());
        self.page.add(starts, out.len());
        starts
    }
}
/// Where the pages of a SEG07 directory start: known before an entry is
/// encoded or read.
#[derive(Default)]
struct PageRule {
    count: usize,
    len: usize,
}
impl PageRule {
    fn starts(&self) -> bool {
        self.count == 0
            || self.count == term_pages::PAGE_TERMS
            || self.len >= term_pages::PAGE_BYTES
    }
    fn add(&mut self, starts: bool, len: usize) {
        if starts {
            *self = Self::default();
        }
        self.count += 1;
        self.len += len;
    }
}
/// A numeric term ends with its value, lowest byte first. SEG07 turns it
/// around, so that values close to each other share their start.
fn turn_number(term: &mut [u8]) {
    if term.first() == Some(&3)
        && let Some(at) = term.len().checked_sub(8)
    {
        term[at..].reverse();
    }
}
pub(super) fn write_posting(
    output: &mut impl Write,
    term: &Term,
    p: Posting,
    packed: bool,
) -> Result<()> {
    write_term(output, term)?;
    write_place(output, p, packed)
}
/// What follows the term in a directory entry.
pub(super) fn write_place(output: &mut impl Write, p: Posting, packed: bool) -> Result<()> {
    output.write_all(&p.offset.to_le_bytes())?;
    output.write_all(&p.count.to_le_bytes())?;
    if packed {
        output.write_all(&p.len.to_le_bytes())?;
    }
    Ok(())
}
/// A term as the SEG05 directory stores it: tag, length-prefixed strings and
/// the numeric value.
pub(super) fn write_term(output: &mut impl Write, term: &Term) -> Result<()> {
    let (tag, parts): (u8, Vec<&str>) = match term {
        Term::Scope(s) => (0, vec![s]),
        Term::Collection(s, c) => (1, vec![s, c]),
        Term::Exact(s, c, f, v) => (2, vec![s, c, f, v]),
        Term::Numeric(s, c, f, _) => (3, vec![s, c, f]),
        Term::Gram(s, g) => (4, vec![s, g]),
        Term::Link(k) => (5, vec![&k.scope, &k.collection, &k.id]),
    };
    output.write_all(&[tag])?;
    for part in parts {
        string(output, part)?;
    }
    if let Term::Numeric(_, _, _, value) = term {
        output.write_all(&value.to_le_bytes())?;
    }
    Ok(())
}

/// How an encoded term compares with `term`: as the two terms do. The bytes
/// are ones `write_term` wrote.
pub(super) fn compare(bytes: &[u8], term: &Term) -> std::cmp::Ordering {
    fn part<'a>(bytes: &mut &'a [u8]) -> &'a [u8] {
        let (len, rest) = bytes.split_first_chunk().expect("an encoded term");
        let (part, rest) = rest.split_at(u32::from_le_bytes(*len) as usize);
        *bytes = rest;
        part
    }
    let (tag, parts): (u8, [&str; 4]) = match term {
        Term::Scope(s) => (0, [s, "", "", ""]),
        Term::Collection(s, c) => (1, [s, c, "", ""]),
        Term::Exact(s, c, f, v) => (2, [s, c, f, v]),
        Term::Numeric(s, c, f, _) => (3, [s, c, f, ""]),
        Term::Gram(s, g) => (4, [s, g, "", ""]),
        Term::Link(k) => (5, [&k.scope, &k.collection, &k.id, ""]),
    };
    let mut order = bytes[0].cmp(&tag);
    let mut rest = &bytes[1..];
    for text in &parts[..[1, 2, 4, 3, 2, 3][tag as usize]] {
        if order.is_ne() {
            return order;
        }
        order = part(&mut rest).cmp(text.as_bytes());
    }
    if let (true, Term::Numeric(_, _, _, value)) = (order.is_eq(), term) {
        let bytes = rest.try_into().expect("an encoded number");
        return i64::from_le_bytes(bytes).cmp(value);
    }
    order
}

impl Builder {
    /// Posting reuse: fully checked record boundaries without term extraction.
    pub(crate) fn from_native_records(
        target: &Path,
        file: &mut File,
        end: u64,
        checksum: u32,
    ) -> Result<(Self, u64)> {
        Self::from_native(target, file, end, checksum, false)
    }
    /// Build references from the entries a source writer just wrote, instead
    /// of reading the source back. The writer checked that each frame read
    /// back from the file equals the bytes written and computed the source
    /// CRC from the file; the entries were validated before they were written.
    pub(crate) fn from_written(
        target: &Path,
        sequence: u64,
        end: u64,
        checksum: u32,
        entries: impl IntoIterator<Item = Result<Written>>,
    ) -> Result<Self> {
        let mut builder = Self::new_layout(target, sequence, end, checksum, true)?;
        for entry in entries {
            match entry? {
                Written::Put {
                    key,
                    offset,
                    len,
                    checksum,
                    version,
                } => {
                    if builder.last_record_key().is_some_and(|last| last >= &key) {
                        return Err(Error::Corrupt(
                            "checkpoint keys must be strictly sorted".into(),
                        ));
                    }
                    if version == 0 || version > sequence {
                        return Err(Error::Corrupt("invalid checkpoint version".into()));
                    }
                    builder.push_record(Record {
                        key,
                        offset,
                        len,
                        checksum,
                        version,
                        deleted: false,
                    })?;
                }
                Written::Delete { key } => builder.add_delete(&key)?,
            }
        }
        Ok(builder)
    }
    /// Build references only from checked native entry boundaries. Nothing is
    /// published until the visitor has checked the complete source/frame CRCs.
    pub(crate) fn from_native(
        target: &Path,
        file: &mut File,
        end: u64,
        checksum: u32,
        index_terms: bool,
    ) -> Result<(Self, u64)> {
        let mut builder = None;
        let (sequence, count) = crate::format::visit_native_prefix(
            file,
            end,
            checksum,
            |offset, seq, tag, bytes, dict| {
                if builder.is_none() {
                    builder = Some(Self::new_layout(target, seq, end, checksum, true)?);
                }
                let b = builder.as_mut().unwrap();
                if tag == 0 {
                    let raw = crate::payload::inflated_with(bytes, dict)?;
                    let view = crate::payload::checked(&raw)?;
                    let (scope, collection, id) = view.key_parts();
                    let key = Key::new(scope, collection, id);
                    if b.last_record_key().is_some_and(|last| last >= &key) {
                        return Err(Error::Corrupt(
                            "checkpoint keys must be strictly sorted".into(),
                        ));
                    }
                    let id = u32::try_from(b.record_count()).map_err(|_| {
                        Error::Invalid("segment exceeds u32 record capacity".into())
                    })?;
                    b.push_record(Record {
                        key,
                        offset,
                        len: u32::try_from(bytes.len()).map_err(|_| bad())?,
                        checksum: crc(bytes),
                        version: view.version(),
                        deleted: false,
                    })?;
                    // Posting reuse needs only key/version/address metadata,
                    // so it never materializes title/text/fields/links here.
                    if index_terms {
                        b.index_document(&view.to_document()?, id)?;
                    }
                } else if let crate::format::Change::Delete { key } =
                    crate::binary_batch::decode_entry(tag, bytes)?
                {
                    b.add_delete(&key)?;
                }
                Ok(())
            },
        )?;
        let builder = match builder {
            Some(builder) => builder,
            None => Self::new_layout(target, sequence, end, checksum, true)?,
        };
        if builder.record_count() != count {
            return Err(bad());
        }
        Ok((builder, sequence))
    }
}
pub(super) struct Input<R> {
    reader: R,
    position: u64,
    end: u64,
}
impl<'a> Input<&'a [u8]> {
    /// Reads the same encodings from bytes in memory.
    pub(super) fn bytes(bytes: &'a [u8]) -> Self {
        Self {
            reader: bytes,
            position: 0,
            end: bytes.len() as u64,
        }
    }
    /// Bytes not read yet.
    pub(super) fn remaining(&self) -> u64 {
        self.end - self.position
    }
}
impl<R: Read> Input<R> {
    pub(super) fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        if N as u64 > self.end - self.position {
            return Err(bad());
        }
        let mut bytes = [0; N];
        self.reader.read_exact(&mut bytes).map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                bad()
            } else {
                Error::Io(e)
            }
        })?;
        self.position += N as u64;
        Ok(bytes)
    }
    pub(super) fn byte(&mut self) -> Result<u8> {
        Ok(self.fixed::<1>()?[0])
    }
    pub(super) fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.fixed()?))
    }
    pub(super) fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.fixed()?))
    }
    pub(super) fn string(&mut self, max: u64) -> Result<String> {
        let len = self.u32()? as u64;
        if len > max || len > self.end - self.position {
            return Err(bad());
        }
        let mut bytes = vec![0; len as usize];
        self.reader.read_exact(&mut bytes).map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                bad()
            } else {
                Error::Io(e)
            }
        })?;
        self.position += len;
        String::from_utf8(bytes).map_err(|_| bad())
    }
    pub(super) fn key(&mut self) -> Result<Key> {
        Ok(Key {
            scope: self.string(1024)?,
            collection: self.string(1024)?,
            id: self.string(1024)?,
        })
    }
    /// The key of a record, alone in these bytes.
    pub(super) fn whole_key(mut self) -> Result<Key> {
        let key = self.key()?;
        (self.position == self.end).then_some(key).ok_or_else(bad)
    }
    /// A term, alone in these bytes.
    pub(super) fn whole_term(mut self) -> Result<Term> {
        let term = self.term()?;
        (self.position == self.end).then_some(term).ok_or_else(bad)
    }
    fn record(&mut self) -> Result<Record> {
        let key = self.key()?;
        let offset = self.u64()?;
        let len = self.u32()?;
        let checksum = self.u32()?;
        let version = self.u64()?;
        let deleted = match self.byte()? {
            0 => false,
            1 => true,
            _ => return Err(bad()),
        };
        Ok(Record {
            key,
            offset,
            len,
            checksum,
            version,
            deleted,
        })
    }
    fn varint(&mut self) -> Result<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(bad())
    }
    fn varint32(&mut self) -> Result<u32> {
        u32::try_from(self.varint()?).map_err(|_| bad())
    }
    /// The next front-coded key, in `key`, which holds the one before.
    fn front(&mut self, key: &mut Vec<u8>) -> Result<()> {
        let (shared, rest) = (self.varint()?, self.varint()?);
        if shared > key.len() as u64 || rest > self.end - self.position {
            return Err(bad());
        }
        let shared = shared as usize;
        key.resize(shared + rest as usize, 0);
        self.reader.read_exact(&mut key[shared..]).map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                bad()
            } else {
                Error::Io(e)
            }
        })?;
        self.position += rest;
        Ok(())
    }
    /// A record of `FrontRecords`; `end` is where the payload before ends.
    fn front_record(&mut self, key: &mut Vec<u8>, end: &mut u64) -> Result<Record> {
        self.front(key)?;
        let deleted = match self.byte()? {
            0 => false,
            1 => true,
            _ => return Err(bad()),
        };
        let mut r = Record {
            key: Input::bytes(key).whole_key()?,
            offset: 0,
            len: 0,
            checksum: 0,
            version: self.varint()?,
            deleted,
        };
        if !deleted {
            r.offset = end.checked_add(self.varint()?).ok_or_else(bad)?;
            r.len = self.varint32()?;
            r.checksum = self.u32()?;
            *end = r.offset.checked_add(r.len.into()).ok_or_else(bad)?;
        }
        Ok(r)
    }
    /// An entry of `FrontTerms`; `key` holds the term before and `offset` is
    /// where its posting ends.
    fn front_posting(
        &mut self,
        starts: bool,
        key: &mut Vec<u8>,
        offset: &mut u64,
    ) -> Result<(Term, Posting)> {
        if starts {
            key.clear();
            *offset = self.varint()?;
        }
        self.front(key)?;
        turn_number(key);
        let term = Input::bytes(key).whole_term();
        turn_number(key);
        let mut posting = Posting::raw(*offset, self.varint32()?);
        posting.len = self.varint32()?;
        *offset = offset.checked_add(posting.len.into()).ok_or_else(bad)?;
        Ok((term?, posting))
    }
    fn posting(&mut self, packed: bool) -> Result<(Term, Posting)> {
        let term = self.term()?;
        let mut posting = Posting::raw(self.u64()?, self.u32()?);
        if packed {
            posting.len = self.u32()?;
        }
        Ok((term, posting))
    }
    pub(super) fn term(&mut self) -> Result<Term> {
        Ok(match self.byte()? {
            0 => Term::Scope(self.string(1024)?),
            1 => Term::Collection(self.string(1024)?, self.string(1024)?),
            2 => Term::Exact(
                self.string(1024)?,
                self.string(1024)?,
                self.string(256)?,
                self.string(MAX_DIRECTORY)?,
            ),
            3 => Term::Numeric(
                self.string(1024)?,
                self.string(1024)?,
                self.string(256)?,
                i64::from_le_bytes(self.fixed()?),
            ),
            4 => Term::Gram(self.string(1024)?, self.string(MAX_DIRECTORY)?),
            5 => Term::Link(self.key()?),
            _ => return Err(bad()),
        })
    }
}
pub(super) fn flags(file: &File, offset: u64) -> Result<bool> {
    let mut bytes = [0; 9];
    read_at(file, offset, &mut bytes)?;
    if &bytes[..8] != DIRECTORY || bytes[8] > 1 {
        return Err(bad());
    }
    Ok(bytes[8] == 1)
}
pub(super) fn read(
    file: &mut File,
    offset: u64,
    len: u64,
    sequence: u64,
    mut accept: impl FnMut(&Record, &mut streaming::Parsed) -> Result<()>,
) -> Result<streaming::Parsed> {
    let refs = flags(file, offset)?;
    let layout = file_layout(file)?;
    let packed = layout.packed();
    let front = layout == Layout::Front;
    // A record and a term take at least this many bytes.
    let (record, term) = if front { (5, 5) } else { (40, 17) };
    let mut header = [0; HEADER_SIZE as usize];
    read_at(file, 0, &mut header)?;
    let source_end = u64::from_le_bytes(header[16..24].try_into().unwrap());
    file.seek(SeekFrom::Start(offset))?;
    let mut input = Input {
        reader: BufReader::with_capacity(64 * 1024, file.take(len)),
        position: 0,
        end: len,
    };
    if &input.fixed::<8>()? != DIRECTORY || input.byte()? != u8::from(refs) {
        return Err(bad());
    }
    let count = input.u32()? as usize;
    let terms = input.u32()? as usize;
    if count as u64 > len / record || terms as u64 > len / term {
        return Err(bad());
    }
    let mut parsed = streaming::empty();
    let mut cursor = HEADER_SIZE;
    let mut source_cursor = 42;
    let mut previous = None;
    let (mut coded, mut end) = (Vec::new(), 0);
    for _ in 0..count {
        let r = if front {
            input.front_record(&mut coded, &mut end)?
        } else {
            input.record()?
        };
        crate::validate_key(&r.key).map_err(|_| bad())?;
        if r.deleted != (r.len == 0)
            || r.len as u64 > crate::MAX_RECORD_BYTES as u64
            || r.version == 0
            || r.version > sequence
            || previous.as_ref().is_some_and(|key| key >= &r.key)
        {
            return Err(bad());
        }
        if refs {
            if r.deleted {
                if r.offset != 0 || r.checksum != 0 {
                    return Err(bad());
                }
            } else {
                if r.offset < source_cursor {
                    return Err(bad());
                }
                source_cursor = r
                    .offset
                    .checked_add(r.len as u64)
                    .filter(|end| *end <= source_end)
                    .ok_or_else(bad)?;
            }
        } else {
            if r.offset != cursor {
                return Err(bad());
            }
            cursor = cursor.checked_add(r.len as u64).ok_or_else(bad)?;
        }
        if !r.deleted {
            parsed.live += 1;
        }
        accept(&r, &mut parsed)?;
        previous = Some(r.key);
    }
    let mut previous = None;
    let (mut rule, mut end) = (PageRule::default(), 0);
    for _ in 0..terms {
        let start = input.position;
        let starts = rule.starts();
        let (term, p) = if front {
            input.front_posting(starts, &mut coded, &mut end)?
        } else {
            input.posting(packed)?
        };
        rule.add(starts, (input.position - start) as usize);
        if p.count == 0
            || p.count as usize > count
            || p.offset != cursor
            || previous.as_ref().is_some_and(|t| t >= &term)
            || (!packed && u64::from(p.len) != u64::from(p.count) * 4)
            || p.len == 0
        {
            return Err(bad());
        }
        cursor = cursor.checked_add(u64::from(p.len)).ok_or_else(bad)?;
        if cursor > offset {
            return Err(bad());
        }
        parsed.entries += p.count as u64;
        if let Term::Collection(s, c) = &term {
            parsed.collections.push((s.clone(), c.clone()));
        }
        parsed.bloom.add(&term);
        let place = (offset + start, offset + input.position);
        if front {
            term_pages::push_entry(&mut parsed.pages, starts, &term, place, p.count)?;
        } else {
            term_pages::push_fence(&mut parsed.pages, &term, place.0, place.1, p.count)?;
        }
        previous = Some(term);
    }
    if input.position != len || cursor != offset {
        return Err(bad());
    }
    parsed.records.shrink_to_fit();
    parsed.ids.shrink_to_fit();
    Ok(parsed)
}
pub(super) fn decode_page(
    bytes: &[u8],
    count: usize,
    layout: Layout,
) -> Result<Vec<(Term, Posting)>> {
    let mut input = Input {
        reader: bytes,
        position: 0,
        end: bytes.len() as u64,
    };
    let mut result = Vec::with_capacity(count);
    let (mut key, mut end) = (Vec::new(), 0);
    for n in 0..count {
        result.push(if layout == Layout::Front {
            input.front_posting(n == 0, &mut key, &mut end)?
        } else {
            input.posting(layout.packed())?
        });
    }
    if input.position != input.end {
        return Err(bad());
    }
    Ok(result)
}

fn copy(
    file: &impl super::handles::Handle,
    output: &mut impl Write,
    start: u64,
    end: u64,
) -> Result<()> {
    if start > end {
        return Err(bad());
    }
    let mut buffer = vec![0; (end - start).min(1024 * 1024) as usize];
    let mut position = start;
    while position < end {
        let n = buffer.len().min((end - position) as usize);
        read_at(file, position, &mut buffer[..n])?;
        output.write_all(&buffer[..n])?;
        position += n as u64;
    }
    Ok(())
}

impl DiskIndex {
    /// Rewrite only a disposable cache. The caller must close/reopen its DB;
    /// the current index handle and query cache continue to refer to old bytes.
    pub(crate) fn repack(&self, path: &Path, layout: crate::IndexCacheLayout) -> Result<()> {
        use crate::IndexCacheLayout as Layout;
        let refs = layout == Layout::BinarySourceReferences;
        if !self.binary_payload {
            return Err(Error::Invalid("SEG05 requires native payloads".into()));
        }
        // Repacked layouts are SEG05/JSON: packed postings are written raw.
        let packed = {
            let mut magic = [0; 8];
            read_at(&self.file, 0, &mut magic)?;
            self::layout(&magic).is_some_and(self::Layout::packed)
        };
        let records = u32::try_from(self.len())
            .map_err(|_| Error::Invalid("SEG05 record capacity".into()))?;
        self.verify_repack_source(path)?;
        let temporary = path.with_extension(format!(
            "repack-{}-{}.tmp",
            std::process::id(),
            TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let result = (|| {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            let mut writer = BufWriter::with_capacity(64 * 1024, file);
            let mut header = [0; HEADER_SIZE as usize];
            read_at(&self.file, 0, &mut header)?;
            header[..8].copy_from_slice(if layout == Layout::JsonPayloadCopy {
                super::MAGIC
            } else {
                MAGIC
            });
            writer.write_all(&header)?;
            let mut offset = HEADER_SIZE;
            if !refs {
                for id in 0..records {
                    let r = self.metadata(id)?;
                    copy(
                        self.payload_file()?,
                        &mut writer,
                        r.offset,
                        r.offset + r.len as u64,
                    )?;
                    offset += r.len as u64;
                }
            }
            let postings_start = offset;
            let mut terms = self.term_cursor();
            let mut count = 0u32;
            let mut old_start = None;
            let mut old_end = 0;
            let mut ids = Vec::new();
            while let Some((_, p)) = terms.next()? {
                old_start.get_or_insert(p.offset);
                old_end = p.offset + u64::from(p.len);
                count = count.checked_add(1).ok_or_else(bad)?;
                if packed {
                    self.posting_ids(p, &mut ids)?;
                    for id in &ids {
                        writer.write_all(&id.to_le_bytes())?;
                    }
                    offset += u64::from(p.count) * 4;
                }
            }
            if let Some(start) = old_start
                && !packed
            {
                copy(&self.file, &mut writer, start, old_end)?;
                offset += old_end - start;
            }
            let mut sink = crate::bounded::Sink::new(&mut writer, MAX_DIRECTORY as usize);
            if layout == Layout::JsonPayloadCopy {
                sink.write_all(b"{\"records\":[")?;
            } else {
                sink.write_all(DIRECTORY)?;
                sink.write_all(&[u8::from(refs)])?;
                sink.write_all(&records.to_le_bytes())?;
                sink.write_all(&count.to_le_bytes())?;
            }
            let mut slot = 0u32;
            let mut payload_offset = HEADER_SIZE;
            let mut source = File::open(crate::manifest::beside(path))?;
            let end = u64::from_le_bytes(header[16..24].try_into().unwrap());
            let checksum = u32::from_le_bytes(header[24..28].try_into().unwrap());
            let (seq, keys) = crate::format::visit_native_prefix(
                &mut source,
                end,
                checksum,
                |position, seq, tag, bytes, dict| {
                    let mut r = self.record(slot)?;
                    if tag == 0 {
                        let raw = crate::payload::inflated_with(bytes, dict)?;
                        let view = crate::payload::checked(&raw)?;
                        if view.key_parts()
                            != (
                                r.key.scope.as_str(),
                                r.key.collection.as_str(),
                                r.key.id.as_str(),
                            )
                            || view.version() != r.version
                            || r.deleted
                            || r.len as usize != bytes.len()
                            || r.checksum != crc(bytes)
                        {
                            return Err(bad());
                        }
                    } else {
                        let crate::format::Change::Delete { key } =
                            crate::binary_batch::decode_entry(tag, bytes)?
                        else {
                            return Err(bad());
                        };
                        if key != r.key || !r.deleted || r.version != seq {
                            return Err(bad());
                        }
                    }
                    r.offset = if refs {
                        if r.deleted { 0 } else { position }
                    } else {
                        payload_offset
                    };
                    payload_offset += r.len as u64;
                    if layout == Layout::JsonPayloadCopy {
                        if slot != 0 {
                            sink.write_all(b",")?;
                        }
                        serde_json::to_writer(&mut sink, &r)?;
                    } else {
                        write_record(&mut sink, &r)?;
                    }
                    slot += 1;
                    Ok(())
                },
            )?;
            if seq != self.sequence || keys != self.len() || slot as usize != self.len() {
                return Err(bad());
            }
            if layout == Layout::JsonPayloadCopy {
                sink.write_all(b"],\"postings\":[")?;
            }
            let mut terms = self.term_cursor();
            let mut n = 0;
            let mut raw_offset = postings_start;
            while let Some((term, p)) = terms.next()? {
                let p = if packed {
                    let raw = Posting::raw(raw_offset, p.count);
                    raw_offset += u64::from(p.count) * 4;
                    raw
                } else {
                    Posting::raw(
                        postings_start + p.offset - old_start.ok_or_else(bad)?,
                        p.count,
                    )
                };
                if layout == Layout::JsonPayloadCopy {
                    if n != 0 {
                        sink.write_all(b",")?;
                    }
                    serde_json::to_writer(&mut sink, &(term, p))?;
                } else {
                    write_posting(&mut sink, &term, p, false)?;
                }
                n += 1;
            }
            if layout == Layout::JsonPayloadCopy {
                sink.write_all(b"]}")?;
            }
            let len = sink.written as u64;
            drop(sink);
            writer.flush()?;
            let checksum = prefix_crc(writer.get_mut(), offset + len)?;
            writer.seek(SeekFrom::Start(offset + len))?;
            let mut footer = (if layout == Layout::JsonPayloadCopy {
                super::FOOTER
            } else {
                FOOTER
            })
            .to_vec();
            footer.extend_from_slice(&offset.to_le_bytes());
            footer.extend_from_slice(&len.to_le_bytes());
            footer.extend_from_slice(&checksum.to_le_bytes());
            footer.extend_from_slice(&crc(&footer).to_le_bytes());
            writer.write_all(&footer)?;
            writer.flush()?;
            crate::durable::sync(writer.get_ref())?;
            drop(writer);
            #[cfg(test)]
            publication_stage("prepared");
            // Independently validate emitted bytes/metadata before replacement.
            drop(DiskIndex::open(
                &temporary,
                Some((end, u32::from_le_bytes(header[24..28].try_into().unwrap()))),
            )?);
            // A crash between unlink and rename loses only a derived cache;
            // normal open rebuilds it from the unchanged checked source.
            crate::durable::remove(path)?;
            #[cfg(test)]
            publication_stage("unlinked");
            crate::durable::rename(&temporary, path)?;
            #[cfg(test)]
            publication_stage("published");
            Ok(())
        })();
        let _ = std::fs::remove_file(&temporary);
        let _ = std::fs::remove_file(temporary.with_extension("records04.idx"));
        result
    }
    fn verify_repack_source(&self, path: &Path) -> Result<()> {
        // Full source validation is also repeated while emitting references.
        // Only immutable native Run paths are accepted by the public caller.
        if self.covering.usable(&self.file)? {
            return Ok(());
        }
        let mut header = [0; HEADER_SIZE as usize];
        read_at(&self.file, 0, &mut header)?;
        let mut file = File::open(crate::manifest::beside(path))?;
        let (seq, count) = crate::format::check_native_prefix(
            &mut file,
            u64::from_le_bytes(header[16..24].try_into().unwrap()),
            u32::from_le_bytes(header[24..28].try_into().unwrap()),
        )?;
        if seq != self.sequence || count != self.len() {
            return Err(bad());
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn builder_stage(stage: &str) {
    if std::env::var("FDB_TEST_BUILDER_STAGE").ok().as_deref() == Some(stage) {
        let marker = std::env::var_os("FDB_TEST_BUILDER_MARKER").unwrap();
        std::fs::write(marker, stage).unwrap();
        loop {
            std::thread::park();
        }
    }
}

#[cfg(test)]
fn publication_stage(stage: &str) {
    if std::env::var("FDB_TEST_REPACK_STAGE").ok().as_deref() == Some(stage) {
        let marker = std::env::var_os("FDB_TEST_REPACK_MARKER").unwrap();
        std::fs::write(marker, stage).unwrap();
        loop {
            std::thread::park();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_builder_checks_final_crc_before_publication_and_handles_empty_checkpoint() {
        let root = std::env::temp_dir().join(format!(
            "fdb-native-builder-{}-{}",
            std::process::id(),
            TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&root).unwrap();
        let source = root.join("source.swdb");
        let target = root.join("source.idx");
        let mut bytes = crate::format::MAGIC_V6.to_vec();
        bytes.extend(
            crate::format::encode(
                7,
                &crate::format::Batch {
                    checkpoint: true,
                    changes: vec![crate::format::Change::Put {
                        stored: StoredDocument {
                            version: 3,
                            document: crate::Document {
                                key: Key::new("s", "c", "a"),
                                title: "東京".into(),
                                text: "actual source".into(),
                                fields: BTreeMap::new(),
                                links: vec![],
                            },
                        },
                    }],
                },
            )
            .unwrap(),
        );
        let expected = crc(&bytes);
        // Valid individual frames but an independently wrong source checksum
        // must drop the unpublished builder and leave the old target untouched.
        std::fs::write(&source, &bytes).unwrap();
        std::fs::write(&target, b"old derived cache").unwrap();
        assert!(
            Builder::from_native(
                &target,
                &mut File::open(&source).unwrap(),
                bytes.len() as u64,
                expected ^ 1,
                false
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"old derived cache");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
        // No entry callback occurs in an empty checkpoint; its frame sequence
        // still initializes a valid SEG05 header/directory.
        let mut empty = crate::format::MAGIC_V6.to_vec();
        empty.extend(
            crate::format::encode(
                9,
                &crate::format::Batch {
                    checkpoint: true,
                    changes: vec![],
                },
            )
            .unwrap(),
        );
        std::fs::write(&source, &empty).unwrap();
        let (builder, seq) = Builder::from_native(
            &target,
            &mut File::open(&source).unwrap(),
            empty.len() as u64,
            crc(&empty),
            true,
        )
        .unwrap();
        assert_eq!(seq, 9);
        let index = builder.finish().unwrap();
        assert_eq!(index.len(), 0);
        assert!(index.source_references);
        drop(index);
        assert!(layout(&std::fs::read(&target).unwrap()[..8]).is_some());
        let resolved = root.canonicalize().unwrap();
        assert!(resolved.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        assert!(
            resolved
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("fdb-native-builder-")
        );
        std::fs::remove_dir_all(resolved).unwrap();
    }

    #[test]
    fn term_codec_roundtrips_all_tags_and_rejects_every_cut_and_invalid_utf8() {
        let values = vec![
            Term::Scope("şirket".into()),
            Term::Collection("şirket".into(), "東京".into()),
            Term::Exact("s".into(), "c".into(), "f".into(), "quote\"\\🦀".into()),
            Term::Numeric("s".into(), "c".into(), "n".into(), i64::MIN),
            Term::Numeric("s".into(), "c".into(), "n".into(), i64::MAX),
            Term::Gram("s".into(), "🦀ab".into()),
            Term::Link(Key::new("s", "c", "x")),
        ];
        let p = Posting::raw(123, 456);
        let mut bytes = Vec::new();
        for term in &values {
            write_posting(&mut bytes, term, p, false).unwrap();
        }
        assert_eq!(
            decode_page(&bytes, values.len(), Layout::Raw).unwrap(),
            values.into_iter().map(|t| (t, p)).collect::<Vec<_>>()
        );
        for cut in 0..bytes.len() {
            assert!(
                decode_page(&bytes[..cut], 7, Layout::Raw).is_err(),
                "cut {cut}"
            );
        }
        let mut bad = Vec::new();
        write_posting(&mut bad, &Term::Scope("a".into()), p, false).unwrap();
        bad[5] = 255;
        assert!(decode_page(&bad, 1, Layout::Raw).is_err());
        bad[0] = 6;
        assert!(decode_page(&bad, 1, Layout::Raw).is_err());
        bad[0] = 0;
        bad[1..5].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode_page(&bad, 1, Layout::Raw).is_err());
        assert!(decode_page(&bytes, 6, Layout::Raw).is_err());
    }
    #[test]
    #[ignore = "subprocess helper for publication kill tests"]
    fn repack_child() {
        let root = std::env::var_os("FDB_TEST_REPACK_ROOT").unwrap();
        crate::Database::open(root)
            .unwrap()
            .repack_index_cache(crate::IndexCacheLayout::BinarySourceReferences)
            .unwrap();
    }
    #[test]
    #[ignore = "subprocess helper for default builder kill tests"]
    fn rebuild_child() {
        let root = std::env::var_os("FDB_TEST_REPACK_ROOT").unwrap();
        crate::Database::open(root)
            .unwrap()
            .check_integrity()
            .unwrap();
    }
    #[test]
    fn process_kill_before_during_and_after_cache_replacement_preserves_sources() {
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};
        let nonce = TEMP.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("fdb-repack-kill-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let doc = crate::Document {
            key: Key::new("shared", "texts", "a"),
            title: "İSTANBUL".into(),
            text: "actual source".into(),
            fields: BTreeMap::new(),
            links: vec![],
        };
        let mut db = crate::Database::open(&root).unwrap();
        db.commit(vec![crate::Mutation::Put {
            document: doc.clone(),
            guard: crate::Guard::Any,
        }])
        .unwrap();
        db.flush().unwrap();
        drop(db);
        let snapshot = || -> Vec<_> {
            let mut files: Vec<_> = std::fs::read_dir(&root)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|s| s == "swdb" || s == "ready"))
                .map(|p| {
                    let bytes = std::fs::read(&p).unwrap();
                    (p, bytes)
                })
                .collect();
            files.sort();
            files
        };
        let before = snapshot();
        for operation in ["REPACK", "BUILDER"] {
            for stage in ["prepared", "unlinked", "published"] {
                if operation == "BUILDER" {
                    // Force the default writer, without any explicit conversion.
                    for entry in std::fs::read_dir(&root).unwrap().flatten() {
                        let path = entry.path();
                        if path.extension().is_some_and(|e| e == "idx")
                            && path
                                .file_stem()
                                .unwrap()
                                .to_string_lossy()
                                .starts_with("run-")
                            && !path.file_stem().unwrap().to_string_lossy().contains('.')
                        {
                            std::fs::remove_file(path).unwrap();
                        }
                    }
                }
                let marker = root.join(format!("stage-{operation}-{stage}"));
                let mut child = Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        if operation == "BUILDER" {
                            "segment::compact::tests::rebuild_child"
                        } else {
                            "segment::compact::tests::repack_child"
                        },
                        "--ignored",
                    ])
                    .env("FDB_TEST_REPACK_ROOT", &root)
                    .env(format!("FDB_TEST_{operation}_STAGE"), stage)
                    .env(format!("FDB_TEST_{operation}_MARKER"), &marker)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap();
                let start = Instant::now();
                while !marker.exists() && start.elapsed() < Duration::from_secs(20) {
                    if child.try_wait().unwrap().is_some() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                let reached = marker.exists();
                let _ = child.kill();
                child.wait().unwrap();
                assert!(reached, "{stage}");
                assert_eq!(snapshot(), before);
                let db = crate::Database::open(&root).unwrap();
                assert_eq!(db.get(&doc.key).unwrap().unwrap().document, doc);
                db.check_integrity().unwrap();
                drop(db);
            }
        }
        let target = root.canonicalize().unwrap();
        assert!(
            target.starts_with(std::env::temp_dir().canonicalize().unwrap())
                && target
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("fdb-repack-kill-")
        );
        std::fs::remove_dir_all(target).unwrap();
        // Process kill keeps the OS cache alive; this is not a power-cut test.
    }
}
