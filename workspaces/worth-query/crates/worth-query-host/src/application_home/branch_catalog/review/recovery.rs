//! Settling approvals and promotions whose fate their process did not learn.
//!
//! Every movement of a target that merges, an approval, a promotion, a direct
//! merge or a reapplication, first settles whatever began on that target and
//! did not learn its fate, under the one lifecycle turn. So at most one such
//! movement of a target is ever unsettled. The commit after its expected
//! revision must match the pinned candidate for a materialized review, or the
//! recorded merge parents for an authored draft. One whose revision is past
//! what history can read back stays settling, and nothing else waits on it.

use crate::application_home::{HomePromotionEntry, HomePromotionFate, HomeReviewEntry};
use worth_query_execution::facade::application_home_integration::{
    home_product_branch, observe_branch_revision, WorthQueryBranchCatalogDenial,
};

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
        if let Ok(occurrence) = self.occurrence_of(branch)
            && let Ok(observed) = self.observe(home_product_branch(occurrence))
        {
            self.resume_pending_settlement(&observed)?;
        }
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

    /// Whether a merge of `target` and `source` landed on `branch` at the
    /// revision after `expected`.
    fn landed_merge(
        &self,
        branch: u64,
        expected: u64,
        (target, source): (Option<u64>, u64),
        candidate: Option<u64>,
    ) -> Result<Landing, BranchDenial> {
        let occurrence = match self.occurrence_of(branch) {
            Err(BranchDenial::BranchIncarnationMismatch) => return Ok(Landing::Not),
            occurrence => home_product_branch(occurrence?),
        };
        let next = expected
            .checked_add(1)
            .ok_or(BranchDenial::ReviewUnreadable)?;
        if self.observe(occurrence)?.reference_generation().get() < next {
            return Ok(Landing::Not);
        }
        let after = match observe_branch_revision(self.graph, self.execution, occurrence, next) {
            Ok(after) => after,
            // The revision is past what can be read back. What landed there is
            // fixed history that no later movement can be mistaken for.
            Err(WorthQueryBranchCatalogDenial::HistoryUnavailable) => return Ok(Landing::Unknown),
            Err(cause) => return Err(cause.into()),
        };
        let mainline = after.parent_commit().map(|parent| parent.ordinal());
        let merged = after.merged_source().map(|parent| parent.ordinal());
        let first = target.is_none_or(|target| mainline == Some(target));
        let reviewed =
            candidate.map_or(first, |commit| after.selected_commit().ordinal() == commit);
        Ok(match reviewed && merged == Some(source) {
            true => Landing::At(ProductRevision(next)),
            false => Landing::Not,
        })
    }

    fn recover_review(&self, entry: &HomeReviewEntry) -> Result<(), BranchDenial> {
        let settlement = entry
            .settlement
            .as_ref()
            .ok_or(BranchDenial::ReviewUnreadable)?;
        let opening = &entry.opening;
        let heads = (Some(opening.target_commit), opening.source_commit);
        let candidate = entry
            .candidate
            .map(|candidate| candidate.review_branch_head);
        match self.landed_merge(
            opening.target_branch,
            settlement.expected_revision,
            heads,
            candidate,
        )? {
            Landing::At(landed) => {
                self.land_review(entry, landed)?;
                self.retire_review_branch(entry)?;
            }
            Landing::Not => self.custody().void_settlement(self.execution, entry.id)?,
            // It stays settling; nothing else waits on it.
            Landing::Unknown => {}
        }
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
        match self.landed_merge(intent.target_branch, intent.expected_revision, heads, None)? {
            Landing::At(revision) => {
                self.land_promotion(entry, revision)?;
                let operation = BranchAuditOperation::PromoteFromFork;
                let promoter = entry
                    .promoter
                    .clone()
                    .unwrap_or_else(|| intent.principal.clone());
                let branch = intent.target_branch;
                self.audit_recovered(operation, promoter, branch, revision);
            }
            Landing::Not => self
                .custody()
                .release_promotion(self.execution, entry.key)?,
            Landing::Unknown => {}
        }
        Ok(self.custody().promotion(entry.key)?.fate)
    }
}

/// What the target's history says of a movement whose fate was not learned.
enum Landing {
    At(ProductRevision),
    Not,
    /// The revision it would have landed at is past what can be read back.
    Unknown,
}
