//! Collection that runs beside commits.
//!
//! The owner of the references cuts a [`BlobSweep`] in the same hold of its
//! publication lock that completes its live set, then releases that lock and
//! collects. A publication after the cut may name only a blob it pinned, and
//! the sweep keeps every blob pinned at the cut or at any time since, even
//! once the pin is gone. So nothing a concurrent commit names is collected.

use std::collections::BTreeSet;

use crate::blob::store::{BlobsState, OpenLease};
use crate::blob::{BlobId, BlobStore, LeaseId};
use crate::Error;

/// One collection pass, cut and not yet run. Dropping it collects nothing.
pub struct BlobSweep {
    pub(super) store: BlobStore,
    id: u64,
    /// [`BlobStore::revision`] at the cut.
    pub(super) revision: u64,
}

impl BlobStore {
    /// Cuts a collection pass. Call it while no reference can be published,
    /// with the live set to pass to [`BlobSweep::reclaim`] complete.
    pub fn begin_sweep(&self) -> Result<BlobSweep, Error> {
        let mut state = self.inner.state()?;
        let kept: BTreeSet<BlobId> = (state.pins.keys())
            .chain(state.archive_pins.keys())
            .chain(&state.young)
            .copied()
            .collect();
        state.next_sweep += 1;
        let id = state.next_sweep;
        state.sweeps.insert(id, kept);
        Ok(BlobSweep {
            store: self.clone(),
            id,
            revision: state.index.revision(),
        })
    }

    /// Moves whenever something was stored, or stopped being owed, that a
    /// collection pass could find to delete. A caller's own references
    /// moving is not seen here.
    pub fn revision(&self) -> u64 {
        self.inner.state_unchecked().index.revision()
    }
}

impl BlobSweep {
    /// The blobs pinned or young at the cut, or pinned since.
    pub(super) fn kept<'a>(&self, state: &'a BlobsState) -> impl Iterator<Item = &'a BlobId> {
        state.sweeps.get(&self.id).into_iter().flatten()
    }
}

impl Drop for BlobSweep {
    fn drop(&mut self) {
        self.store.inner.state_unchecked().sweeps.remove(&self.id);
    }
}

impl BlobsState {
    /// Every open sweep keeps `blob`: a commit may name it from here on.
    pub(super) fn spare(&mut self, blob: BlobId) {
        for kept in self.sweeps.values_mut() {
            kept.insert(blob);
        }
    }

    /// Drops a lease: chunks only it named can now be collected.
    pub(super) fn forget_lease(&mut self, lease: LeaseId) -> Option<OpenLease> {
        self.index.touched();
        self.leases.remove(&lease)
    }
}
