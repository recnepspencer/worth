//! Settling approvals and promotions whose fate their process did not learn.
//!
//! Every movement of a target that merges, an approval, a promotion, a direct
//! merge or a reapplication, first settles whatever began on that target and
//! did not learn its fate, under the one lifecycle turn. So at most one such
//! movement of a target is ever unsettled, and the commit after its expected
//! revision is its own exactly when that commit's two parents are the heads it
//! merged: no other movement could have put a merge of them there.

use worth_query_execution::facade::application_home_integration::{
    home_product_branch, observe_branch_revision,
};
use worth_store_application::{HomePromotionEntry, HomePromotionFate, HomeReviewEntry};

use super::super::audit_trail::BranchAuditOperation;
use super::super::decision::BranchOperation;
use super::super::{BranchDenial, ProductRevision};
use crate::program::InstallableProgram;

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// Settle every approval and promotion that began on `branch` and whose
    /// fate is unknown. The caller holds the lifecycle turn.
    pub(in crate::application_home::branch_catalog) fn recover_pending_on(
        &self,
        branch: u64,
    ) -> Result<(), BranchDenial> {
        let custody = self.custody();
        let (reviews, promotions) = custody.settling(self.execution)?;
        for review in reviews {
            let entry = custody.review(review)?;
            if entry.opening.target_branch == branch {
                self.recover_review(&entry)?;
            }
        }
        for key in promotions {
            let entry = custody.promotion(key)?;
            if entry.intent.target_branch == branch {
                self.recover_promoted(&entry)?;
            }
        }
        Ok(())
    }

    /// The revision after `expected` on `branch`, where a merge of `target` and
    /// `source` landed there.
    fn landed_merge(
        &self,
        branch: u64,
        expected: u64,
        (target, source): (Option<u64>, u64),
    ) -> Result<Option<ProductRevision>, BranchDenial> {
        let occurrence = match self.occurrence_of(branch) {
            Err(BranchDenial::BranchIncarnationMismatch) => return Ok(None),
            occurrence => home_product_branch(occurrence?),
        };
        let next = expected
            .checked_add(1)
            .ok_or(BranchDenial::ReviewUnreadable)?;
        if self.observe(occurrence)?.reference_generation().get() < next {
            return Ok(None);
        }
        let after = observe_branch_revision(self.graph, self.execution, occurrence, next)?;
        let mainline = after.parent_commit().map(|parent| parent.ordinal());
        let merged = after.merged_source().map(|parent| parent.ordinal());
        let first = target.is_none_or(|target| mainline == Some(target));
        Ok((first && merged == Some(source)).then_some(ProductRevision(next)))
    }

    fn recover_review(&self, entry: &HomeReviewEntry) -> Result<(), BranchDenial> {
        let settlement = entry
            .settlement
            .as_ref()
            .ok_or(BranchDenial::ReviewUnreadable)?;
        let opening = &entry.opening;
        let heads = (Some(opening.target_commit), opening.source_commit);
        let landed =
            self.landed_merge(opening.target_branch, settlement.expected_revision, heads)?;
        let Some(landed) = landed else {
            return Ok(self.custody().void_settlement(self.execution, entry.id)?);
        };
        self.land_review(entry, landed)?;
        let operation = BranchAuditOperation::ApproveMerge;
        let branch = opening.target_branch;
        self.audit_recovered(operation, settlement.approver.clone(), branch, landed);
        Ok(())
    }

    /// Settle a promotion whose import began and whose fate was not learned. One
    /// that did not land is allocated again: nothing of it was committed.
    pub(in crate::application_home::branch_catalog) fn recover_promoted(
        &self,
        entry: &HomePromotionEntry,
    ) -> Result<HomePromotionFate, BranchDenial> {
        let intent = &entry.intent;
        let heads = (None, intent.fork_commit);
        let landed = self.landed_merge(intent.target_branch, intent.expected_revision, heads)?;
        match landed {
            Some(revision) => {
                self.land_promotion(entry, revision)?;
                let operation = BranchAuditOperation::PromoteFromFork;
                let branch = intent.target_branch;
                self.audit_recovered(operation, intent.principal.clone(), branch, revision);
            }
            None => self
                .custody()
                .release_promotion(self.execution, entry.key)?,
        }
        Ok(self.custody().promotion(entry.key)?.fate)
    }
}
