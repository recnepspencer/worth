//! Proposing a merge, reading what an approver reviews, and resuming either.

use std::marker::PhantomData;

use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_home_integration::preview_resolved_merge;
use worth_query_execution::facade::branch_merge::{
    WorthQueryMergePreview, WorthQueryMergeResolutions, WorthQueryPreviewOutcome,
    WorthQueryReviewPacket,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_store_application::{HomeReviewEntry, HomeReviewId, HomeReviewOpening, HomeReviewPhase};

use super::super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::super::decision::{operate, BranchOperation};
use super::super::{BranchDenial, ProductRevision};
use super::options::BranchRequestKey;
use super::pinned::{review_heads, PinnedHeads};
use super::session::{MergeSession, Open, Resolved};
use super::{MergeReviewId, ReviewHandleHome};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::{InstallableProgram, Session};

/// A sealed merge awaiting approval, as this handle last saw it.
#[must_use = "dropping the handle keeps the proposal; resume it by its id"]
pub struct MergeProposal<Schema> {
    pub(super) id: HomeReviewId,
    pub(super) revision: u64,
    schema: PhantomData<fn() -> Schema>,
}

impl<Schema> MergeProposal<Schema> {
    pub(super) const fn at_revision(id: HomeReviewId, revision: u64) -> Self {
        Self {
            id,
            revision,
            schema: PhantomData,
        }
    }

    pub const fn id(&self) -> MergeReviewId {
        MergeReviewId(self.id)
    }
}

impl<Schema: ApplicationSchema + 'static> MergeProposal<Schema> {
    /// Withdraw the proposal at this handle's revision. Resume the review
    /// after materialization to cancel with its current revision.
    pub fn cancel<P: InstallableProgram<Schema = Schema>>(
        self,
        agent: &Session<'_, P>,
    ) -> Result<(), (Self, BranchDenial)> {
        let cancelled = operate(agent, |operation| {
            operation.cancel_review((self.id, self.revision))
        });
        cancelled.map_err(|denial| (self, denial))
    }
}

/// What proposing produced. None of these moved the target.
pub enum ProposeOutcome<Schema> {
    /// The target already holds everything the source does. Nothing was recorded.
    AlreadyCurrent {
        revision: ProductRevision,
    },
    Proposed(MergeProposal<Schema>),
    Conflicted(MergeSession<Schema, Open>),
    /// The draft includes a conflict no session choice settles, such as a
    /// workflow disagreement or a graph-law violation. Nothing was recorded.
    Unresolvable(WorthQueryMergePreview),
    /// Proposing again under a key whose review has moved on since: sealed,
    /// settled or cancelled.
    Resumed(ResumedReview<Schema>),
}

/// A review as its Home holds it now.
pub enum ResumedReview<Schema> {
    Open(MergeSession<Schema, Open>),
    Resolved(MergeSession<Schema, Resolved>),
    Proposed(MergeProposal<Schema>),
    /// An approval settled it at this revision of the target.
    Settled {
        revision: ProductRevision,
    },
    Cancelled,
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Propose merging `from`'s head into `into` while `into` is at `expected`.
    /// A merge with conflicts opens a session to resolve them. Proposing again
    /// under the same key returns what the first proposal recorded.
    pub fn propose_merge(
        &self,
        into: WorthQueryProductBranch,
        expected: ProductRevision,
        from: WorthQueryProductBranch,
        key: BranchRequestKey,
    ) -> Result<ProposeOutcome<P::Schema>, BranchDenial> {
        operate(self.session, |operation| {
            let label = BranchLabel::Branch(into);
            operation.audited(BranchAuditOperation::ProposeMerge, label, || {
                operation.propose(into, expected, from, &key)
            })
        })
    }

    /// What the approver of `review` is shown, made again from the heads it
    /// pinned. Its digest is the one the review was sealed with, or the draft
    /// can no longer be made and the review is stale.
    pub fn review_packet(
        &self,
        review: MergeReviewId,
    ) -> Result<WorthQueryReviewPacket, BranchDenial> {
        operate(self.session, |operation| {
            operation.admit_reading()?;
            let entry = operation.custody().review(review.0)?;
            let sealed = entry
                .digest
                .ok_or(BranchDenial::from_review_phase(entry.phase))?;
            let heads = operation.pinned_heads(&entry)?;
            let candidate = operation.review_candidate(&entry)?;
            let draft = operation.review_draft(&entry, &heads)?;
            let packet = draft
                .packet(
                    &entry,
                    &heads,
                    candidate.as_ref().map(|head| *head.selected_commit()),
                )
                .ok_or(BranchDenial::StaleReview)?;
            match packet.digest().bytes() == sealed {
                true => Ok(operation.impacted_packet(packet)),
                false => Err(BranchDenial::StaleReview),
            }
        })
    }

    /// A review as its Home holds it now: a fresh handle at its current revision.
    pub fn resume_review(
        &self,
        review: MergeReviewId,
    ) -> Result<ResumedReview<P::Schema>, BranchDenial> {
        operate(self.session, |operation| {
            operation.admit_reading()?;
            resumed_of(
                &operation.custody().review(review.0)?,
                operation.review_handle_home(),
            )
        })
    }
}

/// A fresh handle on a review at its recorded revision.
fn resumed_of<Schema>(
    entry: &HomeReviewEntry,
    home: ReviewHandleHome,
) -> Result<ResumedReview<Schema>, BranchDenial> {
    Ok(match entry.phase {
        HomeReviewPhase::Open => ResumedReview::Open(MergeSession::at(entry, home)),
        HomeReviewPhase::Sealed => ResumedReview::Resolved(MergeSession::at(entry, home)),
        HomeReviewPhase::Proposed | HomeReviewPhase::Settling => {
            ResumedReview::Proposed(MergeProposal::at_revision(entry.id, entry.revision))
        }
        HomeReviewPhase::Settled => {
            let landed = entry.settlement.as_ref().and_then(|settled| settled.landed);
            let (revision, _) = landed.ok_or(BranchDenial::ReviewUnreadable)?;
            ResumedReview::Settled {
                revision: ProductRevision(revision),
            }
        }
        HomeReviewPhase::Cancelled => ResumedReview::Cancelled,
    })
}

/// What a review recorded under a proposal's key answers that proposal.
fn proposal_outcome<Schema>(
    entry: &HomeReviewEntry,
    home: ReviewHandleHome,
) -> Result<ProposeOutcome<Schema>, BranchDenial> {
    Ok(match resumed_of(entry, home)? {
        ResumedReview::Open(session) => ProposeOutcome::Conflicted(session),
        ResumedReview::Proposed(proposal) => ProposeOutcome::Proposed(proposal),
        resumed => ProposeOutcome::Resumed(resumed),
    })
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    pub(super) fn review_handle_home(&self) -> ReviewHandleHome {
        ReviewHandleHome::issued_by(self.session.home.holds())
    }

    /// Record a proposal of merging `from`'s head into `into` at `expected`.
    fn propose(
        &self,
        into: WorthQueryProductBranch,
        expected: ProductRevision,
        from: WorthQueryProductBranch,
        key: &BranchRequestKey,
    ) -> Result<ProposeOutcome<P::Schema>, BranchDenial> {
        self.admit_reading()?;
        let environments = self.session.home.environments();
        let _turn = environments.lifecycle();
        let request_key = self.request_digest(b"propose", key);
        let custody = self.custody();
        if let Some(entry) = custody.requested_review(&request_key)? {
            return self.replayed_proposal(&entry, into, from);
        }
        self.refuse_fork_branch(into)?;
        self.refuse_fork_branch(from)?;
        let (target, source) = (self.observe(into)?, self.observe(from)?);
        self.admit_merge_protection(&target, &source)?;
        if target.reference_generation().get() != expected.get() {
            return Err(BranchDenial::Moved);
        }
        // Before the target is taken to hold the source already: a reverted
        // merge leaves the source in its history.
        self.refuse_undone_merge(&target, &source)?;
        let previewed = preview_resolved_merge(
            self.graph,
            self.phase,
            &P::merge_policies(),
            (&target, &source),
            &WorthQueryMergeResolutions::default(),
        );
        let preview = match previewed.map_err(BranchDenial::Merge)? {
            WorthQueryPreviewOutcome::AlreadyCurrent => {
                let revision = ProductRevision(target.reference_generation().get());
                return Ok(ProposeOutcome::AlreadyCurrent { revision });
            }
            WorthQueryPreviewOutcome::Preview(preview) => preview,
        };
        // Open a review only when every conflict has an available choice.
        if !preview
            .conflicts()
            .iter()
            .all(|conflict| conflict.resolution_kind().is_some())
        {
            return Ok(ProposeOutcome::Unresolvable(self.impacted(preview)));
        }
        let conflicts = preview.conflicts().len();
        let mut opening = HomeReviewOpening {
            target_branch: target.lifecycle_incarnation().ordinal(),
            target_revision: target.reference_generation().get(),
            target_commit: target.selected_commit().ordinal(),
            source_branch: source.lifecycle_incarnation().ordinal(),
            source_revision: source.reference_generation().get(),
            source_commit: source.selected_commit().ordinal(),
            conflicts: u32::try_from(conflicts).map_err(|_| BranchDenial::ReviewUnreadable)?,
            proposer: self.custody_principal(),
            request_key,
            sealed: None,
        };
        if conflicts == 0 {
            let heads = PinnedHeads { target, source };
            let packet =
                WorthQueryReviewPacket::seal(review_heads(&opening, &heads, None), &preview, []);
            opening.sealed = Some(
                packet
                    .ok_or(BranchDenial::ReviewUnreadable)?
                    .digest()
                    .bytes(),
            );
        }
        let id = custody.open_review(self.execution, opening)?;
        let entry = custody.review(id)?;
        proposal_outcome(&entry, self.review_handle_home())
    }

    /// What a proposal already recorded under its key returns, when it was of
    /// these branches.
    fn replayed_proposal(
        &self,
        entry: &HomeReviewEntry,
        into: WorthQueryProductBranch,
        from: WorthQueryProductBranch,
    ) -> Result<ProposeOutcome<P::Schema>, BranchDenial> {
        let named = (into.occurrence_ordinal(), from.occurrence_ordinal());
        if named != (entry.opening.target_branch, entry.opening.source_branch) {
            return Err(BranchDenial::RequestKeyReused);
        }
        proposal_outcome(entry, self.review_handle_home())
    }
}
