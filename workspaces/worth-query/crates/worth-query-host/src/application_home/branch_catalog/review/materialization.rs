//! Settle a sealed review on its custody-owned branch.
use crate::application_home::{HomeReviewEntry, HomeReviewPhase};
use worth_query_execution::facade::application_home_integration::{
    create_review_branch, home_product_branch, merge_branch, WorthQuerySettlementCouplingContext,
};
use worth_query_execution::facade::branch_merge::WorthQueryMergeOutcome;
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_runtime_world::facade::{CompositeCommitIdentity, ProductBranchObservation};

use super::super::audit_trail::{AuditedOutcome, BranchAuditOperation, BranchLabel};
use super::super::decision::{operate, BranchOperation};
use super::super::{BranchDenial, ProductRevision};
use super::pinned::{PinnedHeads, ReviewDraft};
use super::MergeReviewId;
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

pub(in crate::application_home) const REVIEW_BRANCH_PREFIX: &str = "refs/reviews/";

/// The settled commit a reviewer can inspect through an ordinary branch read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MaterializedReview {
    branch: WorthQueryProductBranch,
    pub review_branch_head: CompositeCommitIdentity,
}

impl MaterializedReview {
    pub const fn branch(&self) -> WorthQueryProductBranch {
        self.branch
    }
}

impl From<&ProductBranchObservation> for MaterializedReview {
    fn from(head: &ProductBranchObservation) -> Self {
        Self {
            branch: home_product_branch(head.lifecycle_incarnation()),
            review_branch_head: *head.selected_commit(),
        }
    }
}

impl AuditedOutcome for MaterializedReview {
    fn audited_revision(&self) -> Option<ProductRevision> {
        None
    }
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Settle the proposal on a Home-owned branch at its pinned target.
    /// Read that branch with `session.clone().on_branch(candidate.branch())`
    /// and obtain the bound digest with `review_packet(review)`.
    pub fn materialize_review(
        &self,
        review: MergeReviewId,
    ) -> Result<MaterializedReview, BranchDenial> {
        operate(self.session, |operation| {
            operation.audited(
                BranchAuditOperation::MaterializeReview,
                BranchLabel::Reviewed(review.0),
                || operation.materialize(review),
            )
        })
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn materialize(&self, review: MergeReviewId) -> Result<MaterializedReview, BranchDenial> {
        self.admit_reading()?;
        let _turn = self.session.home.environments().lifecycle();
        let entry = self.custody().current_review(self.execution, review.0)?;
        if entry.phase != HomeReviewPhase::Proposed {
            return Err(BranchDenial::from_review_phase(entry.phase));
        }
        let heads = self.pinned_heads(&entry)?;
        self.admit_merge_protection(&heads.target, &heads.source)?;
        let draft = self.review_draft(&entry, &heads)?;
        let candidate = self.review_candidate(&entry)?;
        let packet = draft
            .packet(
                &entry,
                &heads,
                candidate.as_ref().map(|head| *head.selected_commit()),
            )
            .ok_or(BranchDenial::StaleReview)?;
        if Some(packet.digest().bytes()) != entry.digest {
            return Err(BranchDenial::StaleReview);
        }
        if let Some(candidate) = candidate {
            return Ok(MaterializedReview::from(&candidate));
        }

        self.retire_review_branch(&entry)?;
        let candidate = self.settle_candidate(&entry, &heads, &draft)?;
        let packet = draft
            .packet(&entry, &heads, Some(*candidate.selected_commit()))
            .ok_or(BranchDenial::StaleReview)?;
        self.custody().bind_review_candidate(
            self.execution,
            (entry.id, entry.revision),
            (
                candidate.lifecycle_incarnation().ordinal(),
                candidate.selected_commit().ordinal(),
                candidate.reference_generation().get(),
            ),
            packet.digest().bytes(),
        )?;
        Ok(MaterializedReview::from(&candidate))
    }

    fn settle_candidate(
        &self,
        entry: &HomeReviewEntry,
        heads: &PinnedHeads,
        draft: &ReviewDraft,
    ) -> Result<ProductBranchObservation, BranchDenial> {
        let name = review_branch_name(entry);
        super::super::admit_branch_from(self.graph, self.execution, &heads.target)?;
        let cut = create_review_branch(
            self.graph,
            self.phase,
            self.execution,
            home_product_branch(heads.target.lifecycle_incarnation()),
            &name,
        )?;
        let branch = home_product_branch(cut);
        let target = self.observe(branch)?;
        // Forking creates the candidate's own component roots at the pinned
        // target. Its fork commit is the merge's first parent.
        if target.parent_commit() != Some(heads.target.selected_commit()) {
            return Err(BranchDenial::StaleReview);
        }
        let source = &heads.source;
        let move_draft = source.selected_commit().ordinal().to_le_bytes();
        let admitted = self.decide_review_materialization(&target, &move_draft)?;
        let principal = self.session.call_principal();
        let families = self.coupled_families();
        let coupling = WorthQuerySettlementCouplingContext {
            principal: &principal,
            families: &families,
        };
        let outcome = merge_branch(
            self.graph,
            self.phase,
            self.scope(),
            &P::merge_policies(),
            (&target, source, &draft.resolutions),
            &admitted,
            Some(&coupling),
        )
        .map(|outcome| self.after_settlement(outcome))
        .map_err(BranchDenial::Merge)?;
        let WorthQueryMergeOutcome::Merged { revision, .. } = outcome else {
            return Err(BranchDenial::StaleReview);
        };
        let candidate = self.observe(branch)?;
        if candidate.reference_generation().get() != revision
            || candidate.parent_commit() != Some(target.selected_commit())
            || candidate.merged_source() != Some(source.selected_commit())
        {
            return Err(BranchDenial::StaleReview);
        }
        self.pinned_heads(entry)?;
        self.settled_reference(BranchAuditOperation::MaterializeReview.code(), &candidate);
        Ok(candidate)
    }

    pub(super) fn review_candidate(
        &self,
        entry: &HomeReviewEntry,
    ) -> Result<Option<ProductBranchObservation>, BranchDenial> {
        let Some(candidate) = entry.candidate else {
            return Ok(None);
        };
        let occurrence = self
            .installed(&review_branch_name(entry))?
            .filter(|occurrence| occurrence.ordinal() == candidate.review_branch)
            .ok_or(BranchDenial::StaleReview)?;
        let head = self.observe(home_product_branch(occurrence))?;
        if head.selected_commit().ordinal() != candidate.review_branch_head
            || head.reference_generation().get() != candidate.branch_revision
            || head.merged_source().map(CompositeCommitIdentity::ordinal)
                != Some(entry.opening.source_commit)
        {
            return Err(BranchDenial::StaleReview);
        }
        Ok(Some(head))
    }

    /// Close a terminal review's candidate or an incomplete materialization.
    pub(super) fn retire_review_branch(&self, entry: &HomeReviewEntry) -> Result<(), BranchDenial> {
        if let Some(occurrence) = self.installed(&review_branch_name(entry))? {
            let branch = home_product_branch(occurrence);
            self.resume_pending_settlement(&self.observe(branch)?)?;
            let closing = self.graph.on_branch(branch).close(self.phase);
            self.session
                .home
                .holds()
                .finish_branch_close(branch, closing)?;
        }
        Ok(())
    }
}

fn review_branch_name(entry: &HomeReviewEntry) -> String {
    format!("{REVIEW_BRANCH_PREFIX}{}", entry.id.ordinal())
}
