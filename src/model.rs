use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Scope is mandatory: use `shared` for shared data and `user:<id>` for private data.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub scope: String,
    pub collection: String,
    pub id: String,
}

impl Key {
    pub fn new(scope: &str, collection: &str, id: &str) -> Self {
        Self {
            scope: scope.into(),
            collection: collection.into(),
            id: id.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub key: Key,
    #[serde(default)]
    pub title: String,
    /// Extracted UTF-8 text, not raw PDF/DOCX bytes.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
    /// Same-scope references; targets may be ingested later.
    #[serde(default)]
    pub links: Vec<Key>,
}

/// A document whose title and text are borrowed, for
/// `Database::commit_borrowed`: the commit encodes them straight from the
/// caller's buffers, with no owned copy.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentRef<'a> {
    pub key: Key,
    pub title: &'a str,
    pub text: &'a str,
    pub fields: BTreeMap<String, Value>,
    pub links: Vec<Key>,
}

/// A `Mutation` whose put borrows its title and text.
#[derive(Debug, Clone)]
pub enum MutationRef<'a> {
    Put {
        document: DocumentRef<'a>,
        guard: Guard,
    },
    Delete {
        key: Key,
        guard: Guard,
    },
}

/// A document's parts, borrowed: what a commit encodes and indexes.
#[derive(Clone, Copy)]
pub(crate) struct DocView<'a> {
    pub key: &'a Key,
    pub title: &'a str,
    pub text: &'a str,
    pub fields: &'a BTreeMap<String, Value>,
    pub links: &'a [Key],
}

impl Document {
    pub(crate) fn view(&self) -> DocView<'_> {
        DocView {
            key: &self.key,
            title: &self.title,
            text: &self.text,
            fields: &self.fields,
            links: &self.links,
        }
    }
}

impl DocumentRef<'_> {
    pub(crate) fn view(&self) -> DocView<'_> {
        DocView {
            key: &self.key,
            title: self.title,
            text: self.text,
            fields: &self.fields,
            links: &self.links,
        }
    }
}

/// One mutation as the commit reads it: a borrowed put or a delete.
pub(crate) enum MutationView<'a> {
    Put(DocView<'a>, &'a Guard),
    Delete(&'a Key, &'a Guard),
}

/// A mutation the streamed commit accepts: owned or borrowed.
pub(crate) trait ViewMutation {
    fn view(&self) -> MutationView<'_>;
}
impl ViewMutation for Mutation {
    fn view(&self) -> MutationView<'_> {
        match self {
            Mutation::Put { document, guard } => MutationView::Put(document.view(), guard),
            Mutation::Delete { key, guard } => MutationView::Delete(key, guard),
        }
    }
}
impl ViewMutation for MutationRef<'_> {
    fn view(&self) -> MutationView<'_> {
        match self {
            MutationRef::Put { document, guard } => MutationView::Put(document.view(), guard),
            MutationRef::Delete { key, guard } => MutationView::Delete(key, guard),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StoredDocument {
    pub document: Document,
    pub version: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Guard {
    #[default]
    Any,
    Missing,
    Version {
        version: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mutation {
    Put {
        document: Document,
        #[serde(default)]
        guard: Guard,
    },
    Delete {
        key: Key,
        #[serde(default)]
        guard: Guard,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub field: String,
    pub min: i64,
    pub max: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub scope: String,
    #[serde(default)]
    pub collection: Option<String>,
    /// AND substring search over title and extracted text.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub exact: BTreeMap<String, Value>,
    #[serde(default)]
    pub ranges: Vec<Range>,
    /// Find documents pointing to this key.
    #[serde(default)]
    pub linked_to: Option<Key>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_limit")]
    pub limit: usize,
    /// Result order; key order by default.
    #[serde(default)]
    pub sort: Sort,
    /// How exactly `Page::total` is counted; `Fast` by default.
    #[serde(default)]
    pub count: Count,
    /// How text terms match; `Prefix` by default.
    #[serde(default)]
    pub matching: Match,
    /// What each hit carries; `Full` by default.
    #[serde(default)]
    pub hits: Hits,
}

fn default_limit() -> usize {
    50
}

/// Direction of a field sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    Asc,
    Desc,
}

/// Result order of a query.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// Key byte order, the cheapest order.
    #[default]
    Key,
    /// An integer field declared in `Options::sorted_fields`, ties by key.
    /// Documents without an integer value come last in both directions.
    /// Offset 0, limit 1..200 and `Count::Fast` only.
    Field { name: String, order: SortOrder },
    /// Best matches first, ties by key. A term counts more the rarer it is,
    /// the more often a document has it, the shorter the document and in the
    /// title; its whole word counts more than a word that starts with it (or,
    /// with `Match::Substring`, contains it). Every term is still required.
    /// Offset + limit at most 4096, limit 1..1000. A text without letters and
    /// digits scores nothing: the order is then by key.
    Relevance,
}
impl Sort {
    pub fn field(name: impl Into<String>, order: SortOrder) -> Self {
        Self::Field {
            name: name.into(),
            order,
        }
    }
}

/// How exactly a query counts its matches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Count {
    /// Stop when the page is full. The total is exact when every match was
    /// seen, otherwise a proved lower bound.
    #[default]
    Fast,
    /// Count every match; the total is always exact.
    Exact,
}

impl Query {
    pub fn new(scope: &str) -> Self {
        Self {
            scope: scope.into(),
            collection: None,
            text: String::new(),
            exact: BTreeMap::new(),
            ranges: vec![],
            linked_to: None,
            offset: 0,
            limit: 50,
            sort: Sort::Key,
            count: Count::Fast,
            matching: Match::Prefix,
            hits: Hits::Full,
        }
    }
}

/// What `Database::commit` accepts per item: a `Mutation`, or a
/// `Result<Mutation>` whose `Err` aborts the commit.
pub trait IntoMutation {
    fn into_mutation(self) -> crate::Result<Mutation>;
}
impl IntoMutation for Mutation {
    fn into_mutation(self) -> crate::Result<Mutation> {
        Ok(self)
    }
}
impl IntoMutation for crate::Result<Mutation> {
    fn into_mutation(self) -> crate::Result<Mutation> {
        self
    }
}

/// Exact when exhausted; otherwise a proved lower bound, never an estimate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchTotal {
    Exact(usize),
    AtLeast(usize),
}
impl MatchTotal {
    /// The exact count, or the proved lower bound.
    pub fn count(&self) -> usize {
        match *self {
            Self::Exact(n) | Self::AtLeast(n) => n,
        }
    }
    pub fn is_exact(&self) -> bool {
        matches!(self, Self::Exact(_))
    }
}
/// What a hit carries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hits {
    /// Key, version and the whole document.
    #[default]
    Full,
    /// Key and version only: no document is read for the page.
    Keys,
}

/// How a query term matches text. A word is a run of letters and digits in
/// the folded text; anything else is a boundary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Match {
    /// The term is a whole word.
    Word,
    /// The term starts a word: "kitap" finds "kitaplarımızdan".
    #[default]
    Prefix,
    /// The term occurs anywhere, inside words too: "tal" finds "kartal".
    Substring,
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub key: Key,
    pub version: u64,
    /// The whole document with `Hits::Full`; `None` with `Hits::Keys`.
    pub document: Option<Document>,
}
impl From<StoredDocument> for Hit {
    fn from(stored: StoredDocument) -> Self {
        Self {
            key: stored.document.key.clone(),
            version: stored.version,
            document: Some(stored.document),
        }
    }
}
impl PartialEq<StoredDocument> for Hit {
    fn eq(&self, other: &StoredDocument) -> bool {
        self.version == other.version && self.document.as_ref() == Some(&other.document)
    }
}
impl Hit {
    /// The stored document of a `Hits::Full` hit.
    pub fn into_stored(self) -> Option<StoredDocument> {
        let version = self.version;
        self.document
            .map(|document| StoredDocument { document, version })
    }
}

/// One page of results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page {
    pub total: MatchTotal,
    pub sequence: u64,
    pub hits: Vec<Hit>,
    /// Current documents found damaged so far (stored bytes that do not match
    /// their checksum). They are in neither `hits` nor `total`, whether or not
    /// they would match; every other document is searched. Writing a document
    /// again repairs it; `start_check` finds and names all damaged ones.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damaged_skipped: usize,
}
fn is_zero(n: &usize) -> bool {
    *n == 0
}
impl Default for Page {
    fn default() -> Self {
        Self::exact(0, 0, Vec::new())
    }
}
impl Page {
    pub(crate) fn exact(total: usize, sequence: u64, hits: Vec<Hit>) -> Self {
        Self {
            total: MatchTotal::Exact(total),
            sequence,
            hits,
            damaged_skipped: 0,
        }
    }
}
/// Opt-in, query-local experiments. Ordinary search retains checked serial execution.
#[derive(Debug, Clone, Copy)]
pub struct SearchExecution {
    pub verification_workers: usize,
    /// Join only candidate ranges separated by at most this many bytes (0 disables).
    pub coalesce_gap_bytes: usize,
    /// Candidate CRC may be reused ONLY for validated, immutable, pinned native sources.
    /// Returned documents still receive their ordinary CRC/schema/identity checks.
    pub reuse_validated_source_crc: bool,
}
impl Default for SearchExecution {
    fn default() -> Self {
        Self {
            verification_workers: 1,
            coalesce_gap_bytes: 0,
            reuse_validated_source_crc: false,
        }
    }
}
/// Successfully unlinked engine-owned obsolete files. This is logical file
/// space, not a measurement of physical disk blocks or total process memory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ReclaimStats {
    pub removed_files: usize,
    pub reclaimed_bytes: u64,
}

/// Test helper: `q` with an exact count, the checked full key-order path.
#[cfg(test)]
pub(crate) fn exact_count(q: &Query) -> Query {
    let mut q = q.clone();
    q.count = Count::Exact;
    q
}
/// Test helper: `q` sorted by `field`.
#[cfg(test)]
pub(crate) fn sorted_by(q: &Query, field: &str, order: SortOrder) -> Query {
    let mut q = q.clone();
    q.sort = Sort::field(field, order);
    q
}
