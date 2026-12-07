//! Approving a reviewed merge: exactly the draft whose digest was reviewed,
//! onto exactly the target head it was drafted against, at most once.

use worth_execution::report::{DenialClass, Reportable as _};
use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_home_integration::{
    home_product_branch, merge_branch, with_workspace_branch_custody,
    WorthQuerySettlementCouplingContext,
};
use worth_query_execution::facade::branch_merge::{WorthQueryMergeOutcome, WorthQueryReviewDigest};
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_runtime_world::facade::ProductBranchObservation;
use worth_store_application::{HomeBranchAudit, HomeReviewEntry, HomeReviewId, HomeReviewPhase};

use super::super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::super::decision::{operate, BranchOperation};
use super::super::promotion::LandedDraft;
use super::super::recomputation::{RecomputedOutput, RecomputedOutputs};
use super::super::{BranchDenial, ProductRevision};
use super::options::BranchRequestKey;
use super::pinned::{PinnedHeads, ReviewDraft};
use super::proposal::MergeProposal;
use super::session::{MergeSession, Resolved};
mod candidate;
use crate::application_home::environment_fork::SessionBranches;
use crate::program::{InstallableProgram, Session};

/// Where an approval landed, and what it derived again there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovedMerge {
    revision: ProductRevision,
    commit: Option<HistoryRefValue>,
    recomputed: RecomputedOutputs,
}

impl ApprovedMerge {
    /// The target's revision once what the approval set aside was derived
    /// again: the one its next move expects. Approving again answers the
    /// target's revision once anything still owed is derived.
    pub const fn settled_revision(&self) -> ProductRevision {
        self.revision
    }

    /// The approval's merge commit, as disclosed, which reverting it names;
    /// absent only where the target's history could not be read once it settled.
    pub const fn settled_commit(&self) -> Option<&HistoryRefValue> {
        self.commit.as_ref()
    }

    /// Each output the approval derived again on its target.
    pub fn recomputed_outputs(&self) -> &[RecomputedOutput] {
        self.recomputed.recomputed()
    }

    /// What the approval derived again, and what it left out of date.
    pub const fn recomputation(&self) -> &RecomputedOutputs {
        &self.recomputed
    }
}

/// Why completing a session refused, and what it left in the caller's hands.
pub enum CompleteRefused<Schema> {
    /// Nothing was submitted.
    NotSubmitted(MergeSession<Schema, Resolved>, BranchDenial),
    /// The draft is proposed, and its approval refused.
    NotSettled(MergeProposal<Schema>, BranchDenial),
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Settle `proposal` onto `into` as the draft whose digest is `reviewed`,
    /// while `into` is at `expected`. Settling needs the ability to read branches
    /// and the merge ability, asked before anything of the proposal is read; or,
    /// where the program declares a reach, the ability to read branches and reach
    /// over every record the source touched, asked once the draft is read and
    /// again where the move is decided (`RebacReachInsufficient` otherwise).
    /// Approving again under the same key and digest returns where the first
    /// approval landed. The caller keeps the proposal whatever the answer.
    pub fn approve_merge(
        &self,
        into: WorthQueryProductBranch,
        proposal: &MergeProposal<P::Schema>,
        reviewed: WorthQueryReviewDigest,
        expected: ProductRevision,
        key: BranchRequestKey,
    ) -> Result<ApprovedMerge, BranchDenial> {
        let landed = operate(self.session, |operation| {
            let label = BranchLabel::Branch(into);
            let outcome = (|| {
                operation.admit_merge_authority()?;
                let key = operation.request_digest(b"approve", &key);
                operation.settle_review(into, proposal.id, (reviewed, expected), key)
            })();
            operation.audit_refusal(BranchAuditOperation::ApproveMerge, label, outcome)
        })?;
        Ok(ApprovedMerge {
            revision: landed.revision,
            commit: landed.commit,
            recomputed: landed.recomputed,
        })
    }
}

impl<Schema: ApplicationSchema + 'static> MergeSession<Schema, Resolved> {
    /// Submit the sealed draft and approve it as the same principal, onto a
    /// target at `expected`. It settles under the caller's own merge ability, as
    /// every change of a session does; reach admits no session: a principal that
    /// stands on reach approves another's proposal with `approve_merge`. Its
    /// approver submitted it, and so authored it, so a target whose protection
    /// requires a distinct approver refuses it: a principal that authored none
    /// of the review approves with `approve_merge`.
    pub fn complete<P: InstallableProgram<Schema = Schema>>(
        self,
        agent: &Session<'_, P>,
        expected: ProductRevision,
        key: BranchRequestKey,
    ) -> Result<ApprovedMerge, CompleteRefused<Schema>> {
        let id = self.id;
        let proposal = self
            .submit_proposal(agent)
            .map_err(|(session, denial)| CompleteRefused::NotSubmitted(session, denial))?;
        let sealed = operate(agent, |operation| {
            operation.admit_whole()?;
            let entry = operation.custody().review(id)?;
            let into = home_product_branch(operation.occurrence_of(entry.opening.target_branch)?);
            let digest = entry.digest.ok_or(BranchDenial::ReviewUnreadable)?;
            Ok((into, WorthQueryReviewDigest::from_bytes(digest)))
        });
        let settled = sealed.and_then(|(into, reviewed)| {
            agent
                .branches()
                .approve_merge(into, &proposal, reviewed, expected, key)
        });
        settled.map_err(|denial| CompleteRefused::NotSettled(proposal, denial))
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn settle_review(
        &self,
        into: WorthQueryProductBranch,
        review: HomeReviewId,
        (reviewed, expected): (WorthQueryReviewDigest, ProductRevision),
        key: [u8; 32],
    ) -> Result<LandedDraft, BranchDenial> {
        let target_branch = self.custody().review(review)?.opening.target_branch;
        if into.occurrence_ordinal() != target_branch {
            return Err(BranchDenial::BranchIncarnationMismatch);
        }
        // One movement of a target at a time: whatever began to settle on it
        // before is settled first, this review included.
        let _turn = self.session.home.environments().lifecycle();
        self.recover_pending_on(target_branch)?;
        let entry = self.custody().review(review)?;
        match entry.phase {
            HomeReviewPhase::Proposed => {}
            HomeReviewPhase::Settled => {
                let landed = settled_under(&entry, &key, reviewed)?;
                self.retire_review_branch(&entry)?;
                return Ok(self.landed(into, landed, RecomputedOutputs::default()));
            }
            phase => return Err(BranchDenial::from_review_phase(phase)),
        }
        let (heads, draft, candidate) = self.reviewed_draft(&entry, reviewed, expected)?;
        let landed = match candidate {
            Some(candidate) => {
                let source = home_product_branch(heads.source.lifecycle_incarnation());
                let candidate_branch = home_product_branch(candidate.lifecycle_incarnation());
                with_workspace_branch_custody(self.graph, into, || {
                    with_workspace_branch_custody(self.graph, source, || {
                        with_workspace_branch_custody(self.graph, candidate_branch, || {
                            let heads = self.pinned_heads(&entry)?;
                            let candidate = self
                                .review_candidate(&entry)?
                                .ok_or(BranchDenial::StaleReview)?;
                            self.settle_candidate_review(
                                &entry,
                                (&heads, &draft, &candidate),
                                (key, expected),
                            )
                        })
                    })
                })?
            }
            None => self.settle_draft(&entry, (heads, draft, reviewed), (key, expected))?,
        };
        self.retire_review_branch(&entry)?;
        Ok(landed)
    }

    /// The draft `entry` sealed, made again, while its digest is `reviewed`
    /// and the target is still at `expected` and the reviewed head.
    fn reviewed_draft(
        &self,
        entry: &HomeReviewEntry,
        reviewed: WorthQueryReviewDigest,
        expected: ProductRevision,
    ) -> Result<(PinnedHeads, ReviewDraft, Option<ProductBranchObservation>), BranchDenial> {
        if entry.digest != Some(reviewed.bytes()) {
            return Err(BranchDenial::StaleReview);
        }
        if expected.get() != entry.opening.target_revision {
            let target = home_product_branch(self.occurrence_of(entry.opening.target_branch)?);
            let current = ProductRevision(self.observe(target)?.reference_generation().get());
            return Err(BranchDenial::ReviewedTargetMoved { current });
        }
        let heads = self.pinned_heads(entry)?;
        self.admit_merge_protection(&heads.target, &heads.source)?;
        let draft = self.review_draft(entry, &heads).map_err(|denial| match denial {
            BranchDenial::ReviewUnreadable | BranchDenial::ConflictNotResolvable
            | BranchDenial::Merge(worth_query_execution::facade::branch_merge::WorthQueryBranchMergeDenial::OwnedParentMissing) => BranchDenial::StaleReview,
            denial => denial,
        })?;
        let candidate = self.review_candidate(entry)?;
        let packet = draft
            .packet(
                entry,
                &heads,
                candidate.as_ref().map(|head| *head.selected_commit()),
            )
            .ok_or(BranchDenial::StaleReview)?;
        match packet.digest() == reviewed {
            true => Ok((heads, draft, candidate)),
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
    ) -> Result<LandedDraft, BranchDenial> {
        // Every record the source touched is admitted again under the approver's
        // own authority: the merge ability, or reach over each of them.
        let authority = self.review_merge_authority(
            &heads.target,
            &heads.source,
            !draft.resolutions.is_empty(),
        )?;
        let admitted = self.decide_reviewed(
            &heads.target,
            (&reviewed.bytes(), &entry.authors),
            &authority,
        )?;
        let approver = self.custody_principal();
        let at = (entry.id, entry.revision);
        (self.custody()).begin_settlement(self.execution, at, (key, expected.get()), approver)?;
        let principal = self.session.call_principal();
        let families = self.coupled_families();
        let coupling = WorthQuerySettlementCouplingContext {
            principal: &principal,
            families: &families,
        };
        let merged = merge_branch(
            self.graph,
            self.phase,
            self.scope(),
            &P::merge_policies(),
            (&heads.target, &heads.source, &draft.resolutions),
            &admitted,
            Some(&coupling),
        )
        .map(|settlement| self.after_settlement(settlement));
        match merged {
            Ok(WorthQueryMergeOutcome::Merged {
                revision,
                merged: _,
                recomputed,
            }) => {
                let revision = ProductRevision(revision);
                let target = home_product_branch(heads.target.lifecycle_incarnation());
                self.settled_branch_write(
                    BranchAuditOperation::ApproveMerge.code(),
                    target,
                    revision,
                );
                self.land_review(entry, revision)?;
                let recomputed = RecomputedOutputs::from_settled(revision, &recomputed);
                Ok(self.landed(target, revision, recomputed))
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

    /// Record where an approval landed. The record names the merge commit, so
    /// what made it is recorded with it, in one record.
    pub(super) fn land_review(
        &self,
        entry: &HomeReviewEntry,
        landed: ProductRevision,
    ) -> Result<(), BranchDenial> {
        let commit = self.commit_at(entry.opening.target_branch, landed)?;
        let landing = (landed.get(), commit.ordinal());
        let settlement = self
            .custody()
            .review(entry.id)?
            .settlement
            .ok_or(BranchDenial::ReviewUnreadable)?;
        let audit = HomeBranchAudit {
            principal: settlement.approver,
            operation: BranchAuditOperation::ApproveMerge.code().to_owned(),
            branch: self.label(BranchLabel::Reviewed(entry.id)),
            revision: Some(landed.get()),
            refusal: None,
        };
        (self.custody()).land_settlement(self.execution, entry.id, landing, audit)?;
        Ok(())
    }
}

/// Where an approval under `key` of the `reviewed` draft landed. Another key or
/// another digest settled nothing.
fn settled_under(
    entry: &HomeReviewEntry,
    key: &[u8; 32],
    reviewed: WorthQueryReviewDigest,
) -> Result<ProductRevision, BranchDenial> {
    let settlement = entry
        .settlement
        .as_ref()
        .ok_or(BranchDenial::ReviewUnreadable)?;
    if entry.digest != Some(reviewed.bytes()) {
        return Err(BranchDenial::StaleReview);
    }
    match (&settlement.key == key, settlement.landed) {
        (true, Some((revision, _))) => Ok(ProductRevision(revision)),
        _ => Err(BranchDenial::ReviewSettled),
    }
}
