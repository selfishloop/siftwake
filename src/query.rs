use crate::engine::Database;
use crate::{Key, Query};
use std::sync::Arc;
impl Database {
    /// Matches of the light WAL layer, in public key order.
    pub(crate) fn delta_matches(&self, query: &Query) -> crate::Result<Vec<Arc<Key>>> {
        let mut keys = self.light_matches(query)?;
        keys.sort_unstable();
        Ok(keys)
    }
}
