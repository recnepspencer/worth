//! Approving a reviewed merge: exactly the draft whose digest was reviewed,
//! onto exactly the target head it was drafted against, at most once.

use worth_execution::report::{DenialClass, Reportable as _};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_home_integration::{
    home_product_branch, merge_branch, observe_branch_revision,
};
use worth_query_execution::facade::branch_merge::{WorthQueryMergeOutcome, WorthQueryReviewDigest};
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_store_application::{
    HomeCommitProvenance, HomeCommitProvenanceKind, HomeReviewEntry, HomeReviewId, HomeReviewPhase,
};

use super::super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::super::decision::{operate, BranchOperation};
use super::super::{BranchDenial, ProductRevision};
use super::options::BranchRequestKey;
use super::pinned::{PinnedHeads, ReviewDraft};
use super::proposal::MergeProposal;
use super::session::{MergeSession, Resolved};
use super::MergeReviewId;
use crate::application_home::environment_fork::SessionBranches;
use crate::program::{InstallableProgram, Session};

/// Why completing a session refused, and what it left in the caller's hands.
pub enum CompleteRefused<Schema> {
    /// Nothing was submitted.
    NotSubmitted(MergeSession<Schema, Resolved>, BranchDenial),
    /// The draft is proposed, and its approval refused.
    NotSettled(MergeProposal<Schema>, BranchDenial),
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Settle `review` onto `into` as the draft whose digest is `reviewed`, while
    /// `into` is at `expected`. Approving again under the same key returns where
    /// the first approval landed. A refusal returns the proposal, still proposed.
    pub fn approve_merge(
        &self,
        into: WorthQueryProductBranch,
        review: MergeReviewId,
        reviewed: WorthQueryReviewDigest,
        expected: ProductRevision,
        key: BranchRequestKey,
    ) -> Result<ProductRevision, (MergeProposal<P::Schema>, BranchDenial)> {
        let approved = operate(self.session, |operation| {
            operation.audited(
                BranchAuditOperation::ApproveMerge,
                BranchLabel::Branch(into),
                || {
                    let key = operation.request_digest(b"approve", &key);
                    operation.settle_review(into, review.0, (reviewed, expected), key)
                },
            )
        });
        approved.map_err(|denial| (self.retained(review.0), denial))
    }

    /// A fresh handle on a proposal a refused approval leaves where it was.
    fn retained(&self, review: HomeReviewId) -> MergeProposal<P::Schema> {
        let revision = operate(self.session, |operation| {
            Ok(operation.custody().review(review)?.revision)
        });
        MergeProposal::at_revision(review, revision.unwrap_or_default())
    }
}

impl<Schema: ApplicationSchema + 'static> MergeSession<Schema, Resolved> {
    /// Submit the sealed draft and approve it as the same principal, onto a
    /// target at `expected`.
    pub fn complete<P: InstallableProgram<Schema = Schema>>(
        self,
        agent: &Session<'_, P>,
        expected: ProductRevision,
        key: BranchRequestKey,
    ) -> Result<ProductRevision, CompleteRefused<Schema>> {
        let id = self.id;
        let proposal = self
            .submit_proposal(agent)
            .map_err(|(session, denial)| CompleteRefused::NotSubmitted(session, denial))?;
        let branches = agent.branches();
        let (into, reviewed) = operate(agent, |operation| {
            let entry = operation.custody().review(id)?;
            let into = home_product_branch(operation.occurrence_of(entry.opening.target_branch)?);
            let digest = entry.digest.ok_or(BranchDenial::ReviewUnreadable)?;
            Ok((into, WorthQueryReviewDigest::from_bytes(digest)))
        })
        .map_err(|denial| {
            CompleteRefused::NotSettled(MergeProposal::at_revision(id, proposal.revision), denial)
        })?;
        branches
            .approve_merge(into, proposal.id(), reviewed, expected, key)
            .map_err(|(proposal, denial)| CompleteRefused::NotSettled(proposal, denial))
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn settle_review(
        &self,
        into: WorthQueryProductBranch,
        review: HomeReviewId,
        (reviewed, expected): (WorthQueryReviewDigest, ProductRevision),
        key: [u8; 32],
    ) -> Result<ProductRevision, BranchDenial> {
        // One settlement or recovery at a time, so a recovery never voids an
        // approval this process is still settling.
        let _turn = self.session.home.environments().lifecycle();
        let entry = loop {
            let entry = self.custody().review(review)?;
            match entry.phase {
                HomeReviewPhase::Proposed => break entry,
                HomeReviewPhase::Settling => self.recover_review(&entry)?,
                HomeReviewPhase::Settled => return settled_under(&entry, &key),
                phase => return Err(BranchDenial::from_review_phase(phase)),
            }
        };
        if into.occurrence_ordinal() != entry.opening.target_branch {
            return Err(BranchDenial::BranchIncarnationMismatch);
        }
        let reviewed_draft = self.reviewed_draft(&entry, reviewed, expected)?;
        self.settle_draft(&entry, reviewed_draft, (key, expected))
    }

    /// The draft `entry` sealed, made again, while its digest is `reviewed`
    /// and the target is still at `expected` and the reviewed head.
    fn reviewed_draft(
        &self,
        entry: &HomeReviewEntry,
        reviewed: WorthQueryReviewDigest,
        expected: ProductRevision,
    ) -> Result<(PinnedHeads, ReviewDraft, WorthQueryReviewDigest), BranchDenial> {
        if entry.digest != Some(reviewed.bytes()) {
            return Err(BranchDenial::StaleReview);
        }
        if expected.get() != entry.opening.target_revision {
            let target = home_product_branch(self.occurrence_of(entry.opening.target_branch)?);
            let current = ProductRevision(self.observe(target)?.reference_generation().get());
            return Err(BranchDenial::ReviewedTargetMoved { current });
        }
        let heads = self.pinned_heads(entry)?;
        let draft = self.review_draft(entry, &heads)?;
        let packet = draft
            .packet(entry, &heads)
            .ok_or(BranchDenial::StaleReview)?;
        match packet.digest() == reviewed {
            true => Ok((heads, draft, reviewed)),
            false => Err(BranchDenial::StaleReview),
        }
    }

    /// Record that the approval began, merge the draft bound to its digest, and
    /// record where it landed or that it did not.
    fn settle_draft(
        &self,
        entry: &HomeReviewEntry,
        (heads, draft, reviewed): (PinnedHeads, ReviewDraft, WorthQueryReviewDigest),
        (key, expected): ([u8; 32], ProductRevision),
    ) -> Result<ProductRevision, BranchDenial> {
        let admitted = self.decide_reviewed(&heads.target, &reviewed.bytes())?;
        let approver = self.custody_principal();
        let at = (entry.id, entry.revision);
        (self.custody()).begin_settlement(self.execution, at, (key, expected.get()), approver)?;
        let merged = merge_branch(
            self.graph,
            self.phase,
            self.scope(),
            &P::merge_policies(),
            (&heads.target, &heads.source, &draft.resolutions),
            &admitted,
        );
        match merged {
            Ok(WorthQueryMergeOutcome::Merged { revision, .. }) => {
                let landed = ProductRevision(revision);
                self.land_review(entry, landed)?;
                Ok(landed)
            }
            Ok(WorthQueryMergeOutcome::AlreadyCurrent | WorthQueryMergeOutcome::Conflicted(_)) => {
                self.custody().void_settlement(self.execution, entry.id)?;
                Err(BranchDenial::StaleReview)
            }
            // Whether it published is the target's to tell: recovery reads it.
            Err(denial) if denial.denial_class() == DenialClass::Indeterminate => {
                Err(BranchDenial::Merge(denial))
            }
            Err(denial) => {
                self.custody().void_settlement(self.execution, entry.id)?;
                Err(BranchDenial::Merge(denial))
            }
        }
    }

    /// Record where an approval landed, and what made the commit.
    fn land_review(
        &self,
        entry: &HomeReviewEntry,
        landed: ProductRevision,
    ) -> Result<(), BranchDenial> {
        let target = home_product_branch(self.occurrence_of(entry.opening.target_branch)?);
        let commit = observe_branch_revision(self.graph, self.execution, target, landed.get())?;
        let commit = commit.selected_commit().ordinal();
        let custody = self.custody();
        custody.land_settlement(self.execution, entry.id, (landed.get(), commit))?;
        let provenance = HomeCommitProvenance {
            branch: entry.opening.target_branch,
            revision: landed.get(),
            commit,
            kind: HomeCommitProvenanceKind::Merge,
            origin: entry.opening.source_commit,
        };
        Ok(custody.record_provenance(self.execution, provenance)?)
    }

    /// Settle a review whose approval began and whose fate was not learned.
    /// The target's history tells: the commit after the expected revision is
    /// the approval's exactly when its parents are the reviewed heads.
    pub(in crate::application_home) fn recover_review(
        &self,
        entry: &HomeReviewEntry,
    ) -> Result<(), BranchDenial> {
        let settlement = entry
            .settlement
            .as_ref()
            .ok_or(BranchDenial::ReviewUnreadable)?;
        let expected = settlement.expected_revision;
        let next = expected
            .checked_add(1)
            .ok_or(BranchDenial::ReviewUnreadable)?;
        let landed = match self.occurrence_of(entry.opening.target_branch) {
            Err(BranchDenial::BranchIncarnationMismatch) => None,
            Err(cause) => return Err(cause),
            Ok(occurrence) => {
                let target = home_product_branch(occurrence);
                let head = self.observe(target)?;
                match head.reference_generation().get() > expected {
                    false => None,
                    true => {
                        let after =
                            observe_branch_revision(self.graph, self.execution, target, next)?;
                        let parents = (after.parent_commit(), after.merged_source());
                        let ours = parents.0.map(|parent| parent.ordinal())
                            == Some(entry.opening.target_commit)
                            && parents.1.map(|parent| parent.ordinal())
                                == Some(entry.opening.source_commit);
                        ours.then_some(ProductRevision(next))
                    }
                }
            }
        };
        match landed {
            Some(landed) => self.land_review(entry, landed),
            None => Ok(self.custody().void_settlement(self.execution, entry.id)?),
        }
    }
}

fn settled_under(entry: &HomeReviewEntry, key: &[u8; 32]) -> Result<ProductRevision, BranchDenial> {
    let settlement = entry
        .settlement
        .as_ref()
        .ok_or(BranchDenial::ReviewUnreadable)?;
    match (&settlement.key == key, settlement.landed) {
        (true, Some((revision, _))) => Ok(ProductRevision(revision)),
        _ => Err(BranchDenial::ReviewSettled),
    }
}
