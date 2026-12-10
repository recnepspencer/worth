//! The one door every front-door read takes into the spine: a read view of
//! a branch for one principal together with the authority posture it was
//! disclosed under, both from the same root. The posture is the spine's
//! own ([`worth_relational::AuthorityPosture`]): the host keeps no record
//! of authority, so nothing here can drift from the rows that decide.

use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{AuthorityPosture, ReadView};

use super::Core;
use crate::Error;

/// A digest of one principal's disclosure posture on one branch: equal
/// for two reads exactly when the same authority decides them, whatever
/// data either reads. Authority about other principals never moves it; a
/// grant, revocation, membership, status or protection change that reaches
/// this principal on this branch, or one of its grant windows opening or
/// lapsing, always does. Under a policy that inherits or withholds through
/// relation edges, it also names the commit that last added, removed or
/// changed such an edge, or moved an existing entity to another place, on
/// the branch. Any other commit leaves it, including one that creates,
/// rewrites or deletes entities, which touches no edge. Caches keyed by it
/// never leak across audiences or across a revocation.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DisclosureFingerprint([u8; 32]);

impl DisclosureFingerprint {
    pub fn bytes(self) -> [u8; 32] {
        self.0
    }
}

impl From<AuthorityPosture> for DisclosureFingerprint {
    fn from(posture: AuthorityPosture) -> Self {
        Self(posture.bytes())
    }
}

/// A view and the posture it was disclosed under, from one root.
pub(crate) struct Fenced {
    pub(crate) posture: DisclosureFingerprint,
    pub(crate) view: ReadView,
}

impl Core {
    /// `principal`'s view of `branch`, at its head or at `commit` fenced by
    /// the head's rights, with the posture that view was disclosed under.
    pub(crate) fn fenced_read(
        &self,
        branch: BranchId,
        principal: EntityId,
        commit: Option<CommitId>,
    ) -> Result<Fenced, Error> {
        let view = self.rel.view(branch, principal, commit)?;
        let posture = view.posture()?.into();
        Ok(Fenced { posture, view })
    }

    /// `principal`'s disclosure posture on `branch` now, without a view:
    /// what a reader holding an older view compares against to learn
    /// whether it must be disclosed afresh.
    pub(crate) fn posture(
        &self,
        principal: EntityId,
        branch: BranchId,
    ) -> Result<DisclosureFingerprint, Error> {
        Ok(self.rel.posture(branch, principal)?.into())
    }
}
