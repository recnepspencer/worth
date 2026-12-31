//! Landing a merge once it is ready: one call previews the merge as the
//! requester may see it, reads its readiness under the target's policy,
//! and lands it bound to exactly the previewed plan, as the requester —
//! never as an actorless system merge. Nothing runs in the background: a
//! merge not ready yet comes back with its review, for the caller to try
//! again when something changed.

use super::{Approval, Reopened};
use worth_home::Receipt;
use worth_query_decl::WorthProgram;
use worth_relational::GateReadiness as Gate;

use super::branches::SessionBranches;
use super::review::MergeReview;
use crate::Error;

/// What trying to land a merge did.
pub enum LandingOutcome<P: WorthProgram> {
    /// The merge landed exactly the plan `review` shows: its commit (or
    /// the head a fast-forward moved to) is `receipt`'s, and `review`
    /// says whether it fast-forwarded and names every row, field value
    /// and edge it landed, as the requester may observe them.
    Landed {
        receipt: Receipt,
        review: MergeReview<P>,
    },
    /// The merge is not ready: a conflict the requester sees is
    /// unresolved, a gate the requester can judge fails, or an approval
    /// rule's quorum is unmet. Nothing landed.
    NotReady {
        review: MergeReview<P>,
        reopened: Reopened,
    },
}

impl<P: WorthProgram> SessionBranches<'_, P> {
    /// Re-evaluate the submitted choices and land only on the reviewed
    /// heads. A movement, a withdrawn choice or a new dispute returns a
    /// fresh review. The caller decides whether to submit it again.
    pub fn land(
        &self,
        review: MergeReview<P>,
        approval: Option<&Approval>,
    ) -> Result<LandingOutcome<P>, Error> {
        let refs = self.ref_transaction()?;
        let heads = refs.check_binding(&review)?;
        self.require(refs.target, worth_authz::Ability::Merge)?;
        let (next, reopened) = review.refresh_on(&self.session.inner.core)?;
        // Recheck publication terms on the refreshed plan. A source-pinned
        // seal may itself depend on contributions that have since moved.
        let current = refs.validate(&next, &self.core().review_work())?;
        let changed_plan = heads != current || review.choices != next.choices;
        let review = next;
        if changed_plan || !ready(&review) {
            return Ok(LandingOutcome::NotReady { review, reopened });
        }
        match refs.submit(&review, approval) {
            Ok(receipt) => Ok(LandingOutcome::Landed { receipt, review }),
            Err(ref error) if matches!(worth_query_runtime::error_inner(error), worth_query_runtime::ErrorInner::Authz(refused) if matches!(**refused, worth_authz::Error::QuorumUnmet { .. })) => {
                Ok(LandingOutcome::NotReady { review, reopened })
            }
            Err(ref error) if matches!(worth_query_runtime::error_inner(error), worth_query_runtime::ErrorInner::Relational(refused) if changed(refused)) =>
            {
                let (review, reopened) = review.refresh()?;
                Ok(LandingOutcome::NotReady { review, reopened })
            }
            Err(refused) => Err(refused),
        }
    }
}

fn changed(error: &worth_relational::Error) -> bool {
    matches!(
        error,
        worth_relational::Error::MergeConflicts { .. } | worth_relational::Error::MergePlanChanged
    )
}

/// Whether `review` shows a merge the requester may land now.
fn ready<P: WorthProgram>(review: &MergeReview<P>) -> bool {
    let readiness = review.readiness();
    review.conflicts().is_empty()
        && review.derived_conflicts().is_empty()
        && (review.landed().is_some() || review.up_to_date())
        && readiness.gates.iter().all(|(_, gate)| *gate != Gate::Fail)
        && readiness
            .approvals
            .iter()
            .all(|(_, progress)| progress.verdict != Gate::Fail)
}

impl<P: WorthProgram> std::fmt::Debug for LandingOutcome<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Landed { receipt, review } => f
                .debug_struct("Landed")
                .field("receipt", receipt)
                .field("review", review)
                .finish(),
            Self::NotReady { review, reopened } => f
                .debug_struct("NotReady")
                .field("review", review)
                .field("reopened", reopened)
                .finish(),
        }
    }
}
