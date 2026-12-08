//! The attempt's commit passes the installed cross-branch admission once.
use super::ActiveAttemptCustody;
use crate::branch::ProductBranchObservation;
use crate::global_relational::blobs::BlobPromotion;
use crate::head_move::{
    admit_head_move, relational_branch, HeadMoveAdmission, HeadMoveFollowerScope, WorldHeadMove,
    WorldHeadMoveKind, WorldHeadMoveRefusal,
};
use crate::history::CompositeRuntimeWorldCommit;

impl ActiveAttemptCustody {
    pub(crate) fn bind_blob_promotion(&mut self, promotion: BlobPromotion) {
        let mut lease = self.lease_resources();
        assert!(lease
            .resources_mut()
            .blob_promotion
            .replace(promotion)
            .is_none());
    }

    pub(crate) fn take_blob_promotion(&mut self) -> Option<BlobPromotion> {
        self.lease_resources().resources_mut().blob_promotion.take()
    }

    pub(crate) fn has_blob_promotion(&self) -> bool {
        self.record
            .state()
            .resources
            .as_ref()
            .is_some_and(|state| state.blob_promotion.is_some())
    }

    /// Admits the attempt's commit unless a durable occurrence already
    /// carried its admitted plan, and returns the witness.
    pub(crate) fn take_commit_admission(
        &mut self,
        expected: &ProductBranchObservation,
        commit: &CompositeRuntimeWorldCommit,
    ) -> Result<HeadMoveAdmission, WorldHeadMoveRefusal> {
        let mut lease = self.lease_resources();
        let resources = lease.resources_mut();
        if let Some(admitted) = resources.head_move.take() {
            return Ok(admitted);
        }
        let mut admission = admit_head_move(
            resources.head_moves.as_ref(),
            &commit_head_move(expected, commit),
        )?;
        if let Some(promotion) = resources.blob_promotion.take() {
            admission.join_blob_promotion(*commit.identity(), promotion);
        }
        Ok(admission)
    }

    /// Admits the commit before its durable occurrence and offers the plan
    /// as a mandatory follower of that occurrence's record.
    pub(crate) fn offer_durable_commit(
        &mut self,
        expected: &ProductBranchObservation,
        commit: &CompositeRuntimeWorldCommit,
        binding: &crate::durability::WorldDurableMediumBinding,
    ) -> Result<Option<HeadMoveFollowerScope>, crate::publication::WorldDurablePublicationDenial>
    {
        use crate::publication::WorldDurablePublicationDenial as Denial;
        let mut admitted = self
            .take_commit_admission(expected, commit)
            .map_err(Denial::CrossBranch)?;
        let scope = admitted
            .offer_durable(
                binding,
                worth_foundational::facade::WorldDurableJournal::Occurrences,
            )
            .map_err(Denial::Medium)?;
        self.lease_resources().resources_mut().head_move = Some(admitted);
        Ok(scope)
    }

    /// The admission and commit a bundled occurrence's follower plans with.
    pub(crate) fn bundled_head_move(
        &self,
        expected: &ProductBranchObservation,
    ) -> (crate::publication::HeadMoves, WorldHeadMove) {
        let state = self.record.state();
        let resources = state
            .resources
            .as_ref()
            .expect("the prepared caller owns its original resources");
        let head_move = WorldHeadMove {
            branch: relational_branch(expected.snapshot()),
            head: Some(resources.commit_identity.clone()),
            kind: WorldHeadMoveKind::Commit { relational: None },
            selected: None,
        };
        (resources.head_moves.clone(), head_move)
    }

    /// Drops a witness whose offer did not publish, so a retry re-admits.
    pub(crate) fn forget_commit_admission(&mut self) {
        drop(self.lease_resources().resources_mut().head_move.take());
    }

    /// Retains a witness whose plan a later member or install settles.
    pub(crate) fn return_commit_admission(&mut self, admitted: HeadMoveAdmission) {
        self.lease_resources().resources_mut().head_move = Some(admitted);
    }
}

/// The head move a commit makes on its expected branch.
fn commit_head_move(
    expected: &ProductBranchObservation,
    commit: &CompositeRuntimeWorldCommit,
) -> WorldHeadMove {
    WorldHeadMove {
        branch: relational_branch(expected.snapshot()),
        head: Some(commit.identity().clone()),
        kind: WorldHeadMoveKind::Commit {
            relational: commit
                .relational_publication_identity()
                .map(|identity| identity.commit_id()),
        },
        selected: None,
    }
}
