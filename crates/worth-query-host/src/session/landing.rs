//! Landing a merge once it is ready: one call previews the merge as the
//! requester may see it, reads its readiness under the target's policy,
//! and lands it bound to exactly the previewed plan, as the requester —
//! never as an actorless system merge. Nothing runs in the background: a
//! merge not ready yet comes back with its review, for the caller to try
//! again when something changed.

use super::MergeResolutions;
use worth_home::Receipt;
use worth_id::BranchId;
use worth_query_decl::WorthProgram;
use worth_relational::GateReadiness as Gate;

use super::branches::SessionBranches;
use super::review::MergeReview;
use crate::Error;

/// A merge to land into the session's branch.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct LandingRequest<P: WorthProgram> {
    pub source: BranchId,
    pub resolutions: Option<MergeResolutions<P>>,
}

/// What trying to land a merge did.
#[derive(Clone)]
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
    NotReady(MergeReview<P>),
}

impl<P: WorthProgram> SessionBranches<'_, P> {
    /// Lands the reviewed plan into the session's branch as its principal.
    /// A conflict or plan change during landing triggers a fresh review
    /// and returns `NotReady` if that review succeeds. If supplied resolutions
    /// are stale at either review, the call returns `MergePlanChanged`
    /// ([`RefusalKind::Stale`](crate::RefusalKind::Stale)).
    ///
    /// Landing rechecks the principal's standing, rights, elevation, quorum
    /// and every gate, including gates the requester could not judge.
    /// A refusal may name the gate and a public rule.
    pub fn try_land(&self, request: &LandingRequest<P>) -> Result<LandingOutcome<P>, Error> {
        let review = self.preview_merge(request.source, request.resolutions.as_ref())?;
        if !ready(&review) {
            return Ok(LandingOutcome::NotReady(review));
        }
        let expected = Some(review.digest());
        match self.merge_branch(request.source, request.resolutions.as_ref(), expected, None) {
            Ok(receipt) => Ok(LandingOutcome::Landed { receipt, review }),
            Err(Error::Authz(refused))
                if matches!(*refused, worth_authz::Error::QuorumUnmet { .. }) =>
            {
                Ok(LandingOutcome::NotReady(review))
            }
            Err(Error::Relational(refused)) if changed(&refused) => {
                let review = self.preview_merge(request.source, request.resolutions.as_ref())?;
                Ok(LandingOutcome::NotReady(review))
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
            Self::NotReady(review) => f.debug_tuple("NotReady").field(review).finish(),
        }
    }
}
