//! A settled movement retains its own admission, never an action's.
use super::{CommitPreview, Evidence, Freshness, PreparedMove};
use crate::{
    publish::group::{FenceCheck, Submission},
    CommitOutcome, Error, Home, Receipt,
};
use std::sync::Arc;
use worth_id::BranchId;
use worth_relational::{
    admit, ActAsPrincipalOp, ActOp, CherryPickOp, CommitOp, DbRoot, GatePass, GatedOp, KeyedRunOp,
    Prepared, Reader, RevertCommitOp,
};
use worth_store::BlobStore;
impl CommitPreview {
    /// Publish a still-current action without repeating settlement.
    pub fn publish(self) -> CommitOutcome {
        // The key is held until the outcome is known, as a run's is.
        let (prepared, fresh, hold) = match self.evidence {
            Evidence::Action(prepared, fresh, hold) => (prepared, fresh, hold),
            Evidence::Merge(..) | Evidence::PreparedMove(..) => {
                return CommitOutcome::ProvenNoEffect(Error::MergePlanChanged)
            }
        };
        let (home, settled) = (&self.home, (prepared, self.base, self.blobs));
        let admission = &home.shared.admission;
        let admitted = match (&hold, fresh.actor) {
            (Some(_), _) => admit::<KeyedRunOp>(admission)
                .map(|pass| home.publish_preview_admitted(&pass, settled, fresh, None)),
            (None, Some(_)) => admit::<ActAsPrincipalOp>(admission)
                .map(|pass| home.publish_preview_admitted(&pass, settled, fresh, None)),
            (None, None) => admit::<ActOp>(admission)
                .map(|pass| home.publish_preview_admitted(&pass, settled, fresh, None)),
        };
        admitted.unwrap_or_else(CommitOutcome::ProvenNoEffect)
    }
}
impl Home {
    /// Consume a reviewed movement through its original instance and audience.
    pub fn land_revert(
        &self,
        branch: BranchId,
        reader: Reader,
        shown: CommitPreview,
    ) -> Result<Receipt, Error> {
        self.publish_movement::<RevertCommitOp>(branch, reader, shown)?
            .into_result()
    }
    /// Publish the prepared pick once, refusing a moved target even for disjoint writes.
    pub fn land_cherry_pick(
        &self,
        branch: BranchId,
        reader: Reader,
        shown: CommitPreview,
    ) -> Result<Receipt, Error> {
        self.publish_movement::<CherryPickOp>(branch, reader, shown)?
            .into_result()
    }
    pub fn publish_signed(
        &self,
        branch: BranchId,
        reader: Reader,
        shown: CommitPreview,
    ) -> Result<CommitOutcome, Error> {
        self.publish_movement::<worth_relational::MergeBranchOp>(branch, reader, shown)
    }
    fn publish_movement<Op: CommitOp>(
        &self,
        branch: BranchId,
        reader: Reader,
        shown: CommitPreview,
    ) -> Result<CommitOutcome, Error> {
        let Evidence::PreparedMove(prepared, fresh, actor, movement) = shown.evidence else {
            return Err(Error::MergePlanChanged);
        };
        let admitted = match movement.as_ref() {
            PreparedMove::Revert(_) => Op::ROW == RevertCommitOp::ROW,
            PreparedMove::CherryPick(..) => Op::ROW == CherryPickOp::ROW,
            PreparedMove::Signed(..) => {
                Op::ROW == worth_relational::MergeBranchOp::ROW && prepared.durable()
            }
        };
        if !admitted
            || !Arc::ptr_eq(&self.shared, &shown.home.shared)
            || actor != reader
            || prepared.branch() != branch
        {
            return Err(Error::MergePlanChanged);
        }
        let pass = admit::<Op>(&self.shared.admission)?;
        Ok(self.publish_preview_admitted(
            &pass,
            (prepared, shown.base, shown.blobs),
            fresh,
            Some(movement),
        ))
    }
    fn publish_preview_admitted<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        (prepared, base, blobs): (Box<Prepared>, Arc<DbRoot>, BlobStore),
        fresh: Freshness,
        movement: Option<Box<PreparedMove>>,
    ) -> CommitOutcome {
        if let Err(closed) = pass.recheck(&self.shared.admission) {
            return CommitOutcome::ProvenNoEffect(closed);
        }
        let branch = prepared.branch();
        let expected = match base.reference(branch) {
            Ok(reference) => reference.token(base.home),
            Err(error) => return CommitOutcome::ProvenNoEffect(error),
        };
        let mut branches = vec![branch];
        branches.extend(prepared.adopted());
        // Hold both reviewed histories through the writer's decision.
        branches.extend(
            movement
                .as_deref()
                .and_then(PreparedMove::source)
                .filter(|&s| s != branch),
        );
        if let Some(PreparedMove::Signed(_, edits, _)) = movement.as_deref() {
            branches = edits.lanes(branches);
        }
        let action = Submission {
            actor: fresh.actor,
            home: self.clone(),
            branch,
            lease: crate::leases::single_subject(prepared.delta()),
            requires_time: fresh.requires_time,
            lease_deadline: fresh.lease_deadline,
            fence: pass.fence(),
            expected: Some(expected),
            check: FenceCheck::Preview {
                base,
                movement,
                invariant_digest: fresh.invariant_digest,
                actor: fresh.actor,
                preview_at: fresh.preview_at,
            },
            prepared,
            blobs,
        };
        self.submit_lanes(pass, action, branches)
    }
}
