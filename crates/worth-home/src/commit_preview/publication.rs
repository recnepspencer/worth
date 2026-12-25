//! A settled movement retains its own admission, never an action's.
use super::{CommitPreview, Evidence, Freshness};
use crate::publish::group::{FenceCheck, Submission};
use crate::{CommitOutcome, Error, Home, Receipt};
use std::sync::Arc;
use worth_id::BranchId;
use worth_relational::{
    admit, ActAsPrincipalOp, ActOp, CommitNode, DbRoot, GatePass, GatedOp, KeyedRunOp, Prepared,
    Reader, RevertCommitOp,
};
use worth_store::BlobStore;

impl CommitPreview {
    /// Publish a still-current action without repeating settlement.
    pub fn publish(self) -> CommitOutcome {
        // The key is held until the outcome is known, as a run's is.
        let (prepared, fresh, hold) = match self.evidence {
            Evidence::Action(prepared, fresh, hold) => (prepared, fresh, hold),
            Evidence::Merge(..) | Evidence::Revert(..) => {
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
        let Evidence::Revert(prepared, fresh, actor, node) = shown.evidence else {
            return Err(Error::MergePlanChanged);
        };
        if !Arc::ptr_eq(&self.shared, &shown.home.shared)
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

    fn publish_preview_admitted<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        (prepared, base, blobs): (Box<Prepared>, Arc<DbRoot>, BlobStore),
        fresh: Freshness,
        revert: Option<Arc<CommitNode>>,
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
        let action = Submission {
            home: self.clone(),
            branch,
            lease: crate::leases::single_subject(prepared.delta()),
            requires_time: fresh.requires_time,
            lease_deadline: fresh.lease_deadline,
            fence: pass.fence(),
            expected: Some(expected),
            check: FenceCheck::Preview {
                base,
                revert,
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
