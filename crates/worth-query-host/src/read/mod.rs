//! Reads: one pinned, immutable snapshot of a branch as one principal may
//! observe it, and the [`ReadAccess`] trait sessions and snapshots share.
//! Every read is decided by the governed disclosure (S8): a row the reader
//! may not see and a row that does not exist answer the same way.

mod access;
mod entity;

use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{DisclosureFingerprint, ReadView};

pub use access::ReadAccess;
pub use entity::DisclosedEntity;
pub(crate) use entity::{disclose_row, slots_of, Slots};

use crate::home::Core;
use crate::Error;

/// What a pinned snapshot holds: the home, the immutable view and the
/// principal it discloses to.
pub(crate) struct Pinned {
    pub(crate) core: Arc<Core>,
    pub(crate) view: ReadView,
    pub(crate) principal: EntityId,
}

/// One branch commit as one principal observes it. It never moves: commits
/// after it are invisible to it, and it keeps the commit's pages alive
/// until the last clone drops. `Send + Sync + Clone`, for parallel readers.
pub struct PinnedSnapshot<P> {
    pinned: Arc<Pinned>,
    program: PhantomData<fn() -> P>,
}

impl<P> Clone for PinnedSnapshot<P> {
    fn clone(&self) -> Self {
        Self {
            pinned: self.pinned.clone(),
            program: PhantomData,
        }
    }
}

impl<P> PinnedSnapshot<P> {
    /// Pins `branch`'s head as `principal` observes it.
    pub(crate) fn head(
        core: &Arc<Core>,
        branch: BranchId,
        principal: EntityId,
    ) -> Result<Self, Error> {
        core.admit()?;
        let view = core.rel.view(branch, principal)?;
        Ok(Self::from_view(core, view, principal))
    }

    /// Pins `commit` of `branch`'s history.
    pub(crate) fn at(
        core: &Arc<Core>,
        branch: BranchId,
        principal: EntityId,
        commit: CommitId,
    ) -> Result<Self, Error> {
        core.admit()?;
        let view = core.rel.view_at(branch, principal, commit)?;
        Ok(Self::from_view(core, view, principal))
    }

    fn from_view(core: &Arc<Core>, view: ReadView, principal: EntityId) -> Self {
        let pinned = Pinned {
            core: core.clone(),
            view,
            principal,
        };
        Self {
            pinned: Arc::new(pinned),
            program: PhantomData,
        }
    }

    pub(crate) fn pinned(&self) -> &Pinned {
        &self.pinned
    }

    pub fn branch(&self) -> BranchId {
        self.pinned.view.branch()
    }

    /// The commit this snapshot shows.
    pub fn commit(&self) -> CommitId {
        self.pinned.view.commit()
    }

    /// The principal this snapshot discloses to.
    pub fn principal(&self) -> EntityId {
        self.pinned.principal
    }

    /// A digest of exactly what this snapshot discloses to its principal:
    /// equal for two principals with the same view of the same commit,
    /// different as soon as one would see a row, field or name the other
    /// would not. Caches keyed by it never leak across audiences.
    pub fn disclosure_fingerprint(&self) -> Result<DisclosureFingerprint, Error> {
        Ok(self.pinned.view.disclosure_fingerprint()?)
    }

    /// How many stored rows reads through this snapshot projected so far.
    pub fn rows_projected(&self) -> u64 {
        self.pinned.view.rows_projected()
    }
}

impl<P> ReadAccess<P> for PinnedSnapshot<P> {
    fn pin(&self) -> Result<PinnedSnapshot<P>, Error> {
        Ok(self.clone())
    }
}
