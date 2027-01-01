//! Unified conflict review for merges, reverts, and cherry-picks.

mod carry;
mod merge;
mod replay;

use worth_id::{BranchId, CommitId};
use worth_merge::ApprovalDigest;
use worth_query_decl::WorthProgram;
use worth_relational::Error::MergePlanChanged;

use super::{Approval, Conflict, HistoryOperation, LandingOutcome, Resolution};
use crate::home::ApprovalReadiness;
use crate::read::WorldRead;
use crate::{ApprovalProposal, Error};

pub(super) use merge::{merge_review, MergeState};
pub(super) use replay::{cherry_pick_review, revert_review, ReplayState};

pub(super) enum ReviewKind<P: WorthProgram> {
    Merge(Box<MergeState<P>>),
    Revert(Box<ReplayState<P>>),
    CherryPick(Box<ReplayState<P>>),
}

/// Unified conflict review handle for [`HistoryOperation::Merge`],
/// [`HistoryOperation::Revert`], and [`HistoryOperation::CherryPick`].
#[must_use]
pub struct ConflictReview<P: WorthProgram> {
    pub(super) kind: ReviewKind<P>,
}

pub(super) fn wrap_merge<P: WorthProgram>(state: MergeState<P>) -> ConflictReview<P> {
    ConflictReview {
        kind: ReviewKind::Merge(Box::new(state)),
    }
}

impl<P: WorthProgram> std::fmt::Debug for ConflictReview<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConflictReview")
            .field("operation", &self.operation())
            .field("conflicts", &self.conflicts())
            .finish()
    }
}

impl<P: WorthProgram> ConflictReview<P> {
    /// Which history operation this review covers.
    pub fn operation(&self) -> HistoryOperation {
        match &self.kind {
            ReviewKind::Merge(_) => HistoryOperation::Merge,
            ReviewKind::Revert(_) => HistoryOperation::Revert,
            ReviewKind::CherryPick(_) => HistoryOperation::CherryPick,
        }
    }

    /// Every disclosed conflict awaiting a decision.
    pub fn conflicts(&self) -> &[Conflict] {
        match &self.kind {
            ReviewKind::Merge(m) => &m.binding.disputes.items,
            ReviewKind::Revert(r) | ReviewKind::CherryPick(r) => &r.disputes.items,
        }
    }

    /// Record a resolution for one disclosed conflict, enforcing operation-specific
    /// legality and authorization on the issuing review's heads.
    pub fn resolve(
        &mut self,
        conflict: &Conflict,
        choice: impl Into<Resolution>,
    ) -> Result<(), Error> {
        let choice = choice.into();
        match &mut self.kind {
            ReviewKind::Merge(m) => m.resolve(conflict, choice),
            ReviewKind::Revert(r) | ReviewKind::CherryPick(r) => r.resolve(conflict, choice),
        }
    }

    /// The resolution recorded for `conflict`, if any, under current disclosure.
    pub fn chosen(&self, conflict: &Conflict) -> Result<Option<Resolution>, Error> {
        match &self.kind {
            ReviewKind::Merge(m) => m.chosen(conflict),
            ReviewKind::Revert(r) | ReviewKind::CherryPick(r) => r.chosen(conflict),
        }
    }

    /// Each unanswered conflict in display order. A stale review or
    /// disclosure failure aborts the entire answer, including its count.
    pub fn unresolved(&self) -> Result<Vec<&Conflict>, Error> {
        self.unanswered()
            .map(|entry| entry.map(|(_, conflict)| conflict))
            .collect()
    }

    pub(super) fn unanswered(&self) -> impl Iterator<Item = Result<(usize, &Conflict), Error>> {
        self.conflicts()
            .iter()
            .enumerate()
            .filter_map(|(index, conflict)| {
                self.chosen(conflict)
                    .map(|choice| choice.is_none().then_some((index, conflict)))
                    .transpose()
            })
    }

    /// Approval digest sealing this review's current plan and resolutions.
    pub fn digest(&self) -> Result<ApprovalDigest, Error> {
        match &self.kind {
            ReviewKind::Merge(m) => Ok(m.binding.proposal.digest()),
            ReviewKind::Revert(r) | ReviewKind::CherryPick(r) => Ok(r.plan.digest()),
        }
    }

    /// The approval proposal for a merge review.
    pub fn proposal(&self) -> Result<&ApprovalProposal, Error> {
        match &self.kind {
            ReviewKind::Merge(m) => Ok(&m.binding.proposal),
            ReviewKind::Revert(_) | ReviewKind::CherryPick(_) => Err(Error::unsupported(
                "conflict_review",
                "only merge reviews carry an approval proposal",
            )),
        }
    }

    /// Disclosed gates and approval clauses for a merge review.
    pub fn readiness(&self) -> Result<&ApprovalReadiness, Error> {
        match &self.kind {
            ReviewKind::Merge(m) => Ok(&m.readiness),
            ReviewKind::Revert(_) | ReviewKind::CherryPick(_) => Err(Error::unsupported(
                "conflict_review",
                "only merge reviews carry approval readiness",
            )),
        }
    }

    /// Source branch for a merge review.
    pub fn source(&self) -> Result<BranchId, Error> {
        match &self.kind {
            ReviewKind::Merge(m) => Ok(m.binding.branches()?.0.source),
            ReviewKind::Revert(_) | ReviewKind::CherryPick(_) => Err(Error::unsupported(
                "conflict_review",
                "only merge reviews have a source branch",
            )),
        }
    }

    /// Rebuild a merge review on current heads, replaying only disclosed answers
    /// to unchanged conflicts and returning any reopened conflicts.
    pub fn refresh(&mut self) -> Result<Vec<Conflict>, Error> {
        match &mut self.kind {
            ReviewKind::Merge(m) => {
                let (next, reopened) = m.refresh_on(&m.core()?)?;
                **m = next;
                Ok(reopened)
            }
            ReviewKind::Revert(_) | ReviewKind::CherryPick(_) => Err(Error::unsupported(
                "conflict_review",
                "only merge reviews can be refreshed",
            )),
        }
    }

    /// Inspect target, source and one common ancestor under this review's
    /// disclosure fence. With multiple merge bases, select one by index.
    /// A replay has one base. Revert applies the parent over the selected commit.
    pub fn with_sides<R>(
        &self,
        base: usize,
        read: impl FnOnce(&WorldRead<'_, P>, &WorldRead<'_, P>, &WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        match &self.kind {
            ReviewKind::Merge(m) => {
                let id = *m.binding.bases.get(base).ok_or(MergePlanChanged)?;
                let core = m.core()?;
                m.with_views(None, |[target, source], _| {
                    replay::inspect_sides(
                        &core,
                        m.binding.reader,
                        [
                            target.revision(target.commit())?,
                            source.revision(source.commit())?,
                            target.revision(id)?,
                        ],
                        read,
                    )
                })
            }
            ReviewKind::Revert(r) if base == 0 => {
                r.inspect_sides(|target, selected, parent| read(target, parent, selected))
            }
            ReviewKind::CherryPick(r) if base == 0 => r.inspect_sides(read),
            ReviewKind::Revert(_) | ReviewKind::CherryPick(_) => Err(MergePlanChanged.into()),
        }
    }
    pub fn base_count(&self) -> usize {
        match &self.kind {
            ReviewKind::Merge(m) => m.binding.bases.len(),
            ReviewKind::Revert(_) | ReviewKind::CherryPick(_) => 1,
        }
    }
    /// Inspect the unpublished, settled candidate snapshot for this review.
    pub fn with_candidate<R>(
        &self,
        f: impl FnOnce(&WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        match &self.kind {
            ReviewKind::Merge(m) => m.with_candidate(f),
            ReviewKind::Revert(r) => r.with_candidate(f),
            ReviewKind::CherryPick(c) => c.with_candidate(f),
        }
    }

    /// Commit this review atomically on its target branch.
    ///
    /// For governed merges, carries the [`BranchIntent`](crate::BranchIntent)
    /// bound when [`SessionBranches::governed`](crate::SessionBranches::governed)
    /// opened the review; supply any required step-up [`FreshAuthProof`](crate::FreshAuthProof)
    /// in `proof`.
    pub fn commit(
        self,
        approval: Option<&Approval>,
        proof: Option<&crate::FreshAuthProof>,
    ) -> Result<LandingOutcome<P>, Error> {
        match self.kind {
            ReviewKind::Merge(m) => m.commit(approval, proof),
            ReviewKind::Revert(r) => r.commit(false),
            ReviewKind::CherryPick(c) => c.commit(true),
        }
    }

    pub(super) fn merge_state(&self) -> Result<&MergeState<P>, Error> {
        match &self.kind {
            ReviewKind::Merge(m) => Ok(m),
            ReviewKind::Revert(_) | ReviewKind::CherryPick(_) => Err(MergePlanChanged.into()),
        }
    }

    /// Clone a merge review preserving its current conflict decisions.
    pub fn clone_merge(&self) -> Result<Self, Error> {
        Ok(wrap_merge(self.merge_state()?.clone()))
    }

    pub(crate) fn carry_merge(&mut self, earlier: &Self) -> Result<Vec<Conflict>, Error> {
        let earlier = earlier.merge_state()?;
        match &mut self.kind {
            ReviewKind::Merge(m) => m.carry(earlier),
            ReviewKind::Revert(_) | ReviewKind::CherryPick(_) => Err(MergePlanChanged.into()),
        }
    }

    pub(crate) fn fast_forward(&self) -> bool {
        matches!(&self.kind, ReviewKind::Merge(m) if m.fast_forward)
    }

    pub(crate) fn up_to_date(&self) -> bool {
        matches!(&self.kind, ReviewKind::Merge(m) if m.up_to_date)
    }

    pub(crate) fn revert_commits(&self) -> Result<(CommitId, CommitId, CommitId), Error> {
        match &self.kind {
            ReviewKind::Revert(r) => Ok((r.plan.current(), r.plan.selected(), r.plan.before())),
            ReviewKind::Merge(_) | ReviewKind::CherryPick(_) => Err(Error::unsupported(
                "conflict_review",
                "only revert reviews have commit history coordinates",
            )),
        }
    }

    pub(crate) fn inspect_revert_sides<R>(
        &self,
        read: impl FnOnce(&WorldRead<'_, P>, &WorldRead<'_, P>, &WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        match &self.kind {
            ReviewKind::Revert(r) => r.inspect_sides(read),
            ReviewKind::Merge(_) | ReviewKind::CherryPick(_) => Err(Error::unsupported(
                "conflict_review",
                "only revert reviews have three history sides",
            )),
        }
    }
}
