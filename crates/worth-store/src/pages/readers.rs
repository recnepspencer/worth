//! Which published revisions snapshot readers of any process still hold.

use crate::media::ReaderExclusion;
use crate::pages::index_generation;
use crate::{Error, Media};

/// One look at every index file, keeping new readers out while it lives.
pub(crate) struct SnapshotReaders {
    /// The oldest generation a reader holds.
    oldest: Option<u64>,
    newest_index: u64,
    _excluded: Vec<ReaderExclusion>,
}

impl SnapshotReaders {
    pub(crate) fn exclude(media: &dyn Media) -> Result<Self, Error> {
        let mut readers = Self {
            oldest: None,
            newest_index: 0,
            _excluded: Vec::new(),
        };
        for file in media.list("pages")? {
            let name = format!("pages/{file}");
            let Some(generation) = index_generation(&name) else {
                continue;
            };
            readers.newest_index = readers.newest_index.max(generation);
            match media.exclude_readers(&name)? {
                Some(excluded) => readers._excluded.push(excluded),
                None => {
                    let oldest = readers.oldest.unwrap_or(generation);
                    readers.oldest = Some(oldest.min(generation));
                }
            }
        }
        Ok(readers)
    }

    /// The newest generation a reader could have opened by now.
    pub(crate) fn newest_index(&self) -> u64 {
        self.newest_index
    }

    /// Whether a reader opened `generation` or an earlier one.
    pub(crate) fn hold_through(&self, generation: u64) -> bool {
        self.oldest.is_some_and(|oldest| oldest <= generation)
    }
}
