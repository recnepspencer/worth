//! Reads: one pinned, immutable snapshot of a branch as one principal may
//! observe it, and the [`ReadAccess`] trait sessions and snapshots share.
//! Every read is decided by the governed disclosure (S8): a row the reader
//! may not see and a row that does not exist answer the same way.

mod access;
mod memo;

use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{BranchId, CommitId, EntityId};

pub use access::ReadAccess;
pub use memo::{Confined, Reading};

use crate::disclose::Pinned;
use crate::home::{Core, DisclosureFingerprint};
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// One branch commit as one principal observes it. It never moves: commits
/// after it are invisible to it, and it keeps the commit's pages alive
/// until the last clone drops. Its rows are disclosed by the principal's
/// authority as it stands at each read, so a revocation reaches a
/// snapshot taken before it. `Send + Sync + Clone`, for parallel readers.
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
        core.admit(FrontDoorOp::Read)?;
        let posture = core.live_posture(principal, branch)?;
        let view = core.rel.view(branch, principal, None)?;
        Ok(Self::from_view(core, (posture, view), principal))
    }

    /// Pins `commit` of `branch`'s history.
    pub(crate) fn at(
        core: &Arc<Core>,
        branch: BranchId,
        principal: EntityId,
        commit: CommitId,
    ) -> Result<Self, Error> {
        core.admit(FrontDoorOp::Read)?;
        let posture = core.live_posture(principal, branch)?;
        let view = core.rel.view(branch, principal, Some(commit))?;
        Ok(Self::from_view(core, (posture, view), principal))
    }

    fn from_view(
        core: &Arc<Core>,
        disclosed: (DisclosureFingerprint, worth_relational::ReadView),
        principal: EntityId,
    ) -> Self {
        Self {
            pinned: Arc::new(Pinned::new(core.clone(), disclosed, principal)),
            program: PhantomData,
        }
    }

    pub(crate) fn pinned(&self) -> &Pinned {
        &self.pinned
    }

    pub fn branch(&self) -> BranchId {
        self.pinned.branch()
    }

    /// The commit this snapshot shows.
    pub fn commit(&self) -> CommitId {
        self.pinned.commit()
    }

    /// The principal this snapshot discloses to.
    pub fn principal(&self) -> EntityId {
        self.pinned.principal
    }

    /// The principal's disclosure posture on this snapshot's branch now:
    /// what decides what it may see, never the data it reads. Unrelated
    /// commits leave it byte-identical; a grant, a revocation or a window
    /// opening or lapsing moves it at once. Under a policy that inherits
    /// or withholds through relation edges, the edges decide too, so it is
    /// bound to the branch's current head and every head move rotates it.
    /// Two principals with the same authority share it only when they are
    /// the same principal on the same branch. Caches keyed by it (with
    /// what they read) never leak across audiences or across a revocation.
    pub fn disclosure_fingerprint(&self) -> Result<DisclosureFingerprint, Error> {
        self.pinned.posture()
    }

    /// How many stored rows reads through this snapshot projected so far.
    pub fn rows_projected(&self) -> u64 {
        self.pinned.rows_projected()
    }
}

impl<P> ReadAccess<P> for PinnedSnapshot<P> {
    fn pin(&self) -> Result<PinnedSnapshot<P>, Error> {
        Ok(self.clone())
    }
}
