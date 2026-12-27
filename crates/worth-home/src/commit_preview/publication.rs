//! A settled movement retains its own admission, never an action's.
use super::{CommitPreview, Evidence, Freshness, PreparedMove};
use crate::{
    publish::group::{FenceCheck, Submission},
    CommitOutcome, Error, Home, Receipt,
};
use std::sync::Arc;
use worth_id::BranchId;
use worth_relational::{
    admit, ActAsPrincipalOp, ActOp, DbRoot, GatePass, GatedOp, KeyedRunOp, Prepared, Reader,
    RevertCommitOp,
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
        let Evidence::PreparedMove(prepared, fresh, actor, node) = shown.evidence else {
            return Err(Error::MergePlanChanged);
        };
        if !Arc::ptr_eq(&self.shared, &shown.home.shared)
            || !matches!(*node, PreparedMove::Revert(_))
            || actor != reader
            || prepared.branch() != branch
        {
            return Err(Error::MergePlanChanged);
        }
        let pass = admit::<RevertCommitOp>(&self.shared.admission)?;
        self.publish_preview_admitted(
            &pass,
            (prepared, shown.base, shown.blobs),
            fresh,
            Some(node),
        )
        .into_result()
    }
    pub fn publish_signed(
        &self,
        branch: BranchId,
        reader: Reader,
        shown: CommitPreview,
    ) -> Result<CommitOutcome, Error> {
        let Evidence::PreparedMove(p, f, actor, m) = shown.evidence else {
            return Err(Error::MergePlanChanged);
        };
        if !Arc::ptr_eq(&self.shared, &shown.home.shared)
            || !matches!(*m, PreparedMove::Signed(..))
            || actor != reader
            || p.branch() != branch
            || !p.durable()
        {
            return Err(Error::MergePlanChanged);
        }
        let pass = admit::<worth_relational::MergeBranchOp>(&self.shared.admission)?;
        Ok(self.publish_preview_admitted(&pass, (p, shown.base, shown.blobs), f, Some(m)))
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
        if let Some(PreparedMove::Signed(source, edits, _)) = movement.as_deref() {
            branches.push(*source);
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
