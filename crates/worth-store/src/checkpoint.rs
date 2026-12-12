//! The one checkpoint.
//!
//! A checkpoint first persists the blob index of every segment whose
//! entries changed (one segment sync and one index file each), then seals
//! the WAL (every committed record durable, a fresh segment open), writes
//! back and syncs every page reachable from the new roots (and from pinned
//! roots), durably writes the page index, and then publishes all of it with one `atomic_replace` of the manifest. Only after
//! that publication does it delete WAL segments wholly at or below the
//! cutoff, admit retired page slots for reuse and release young blobs to
//! garbage collection. A crash before publication leaves the previous
//! checkpoint intact; one after it leaves at most stale files that the next
//! recovery removes.

use crate::manifest::{Manifest, MANIFEST_NAME};
use crate::{Error, Lsn, PageRef, Store};

/// What a published checkpoint covered.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckpointReceipt {
    /// Records through this LSN need no replay.
    pub lsn: Lsn,
    pub generation: u64,
    pub retired_segments: usize,
    pub retired_pages: usize,
}

impl Store {
    /// Publishes `roots` as the durable page state that reflects every
    /// record through `through`, and retires the WAL before it.
    pub fn checkpoint(&self, roots: &[PageRef], through: Lsn) -> Result<CheckpointReceipt, Error> {
        let mut manifest = self.manifest.lock();
        let last = self.wal.last_lsn();
        if through.get() > last {
            return Err(Error::CheckpointAhead {
                through: through.get(),
                last,
            });
        }
        if through.get() < manifest.checkpoint_lsn {
            return Err(Error::CheckpointBehind {
                through: through.get(),
                checkpointed: manifest.checkpoint_lsn,
            });
        }
        self.blobs.persist_index()?;
        let sealed = self.wal.seal()?;
        let generation = manifest.checkpoint_generation + 1;
        let pages = self.pages.checkpoint(roots, generation)?;
        let (retired, wal_first_segment) = self.wal.retirement(through.get());
        let next = Manifest {
            durable_through: manifest.durable_through.max(sealed).max(through.get()),
            checkpoint_lsn: through.get(),
            checkpoint_generation: generation,
            wal_first_segment,
            page_index: generation,
            roots: roots.to_vec(),
            ..manifest.clone()
        };
        let published = next
            .encode()
            .and_then(|bytes| self.media.atomic_replace(MANIFEST_NAME, &bytes));
        if let Err(error) = published {
            self.pages.abandoned();
            return Err(error);
        }
        // Published: apply every in-memory effect before any deletion can
        // fail. A file a failed deletion leaves behind is stale to the next
        // recovery, which removes it.
        let previous_index = std::mem::replace(&mut *manifest, next).page_index;
        self.wal.forget(&retired);
        self.blobs.checkpointed();
        let mut deleted = self.pages.published(previous_index);
        for segment in &retired {
            deleted = deleted.and(self.media.remove(&segment.name()));
        }
        deleted?;
        Ok(CheckpointReceipt {
            lsn: through,
            generation,
            retired_segments: retired.len(),
            retired_pages: pages.retired,
        })
    }
}
