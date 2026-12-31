//! Reviewing, atomically landing (merge + close in one WAL frame), and
//! rejecting open intake branches.
use worth_query_decl::WorthProgram;
use worth_query_host::{Approval, BranchId, ConflictReview, Receipt, Session};
use worth_query_ops::{OpsErrorExt, OpsRefTransactionExt};

use super::Intakes;
use crate::{Error, StagingPolicy};

impl<P: WorthProgram> Intakes<P> {
    /// Every open intake of `policy`, in name order.
    pub fn open_intakes(&self, policy: StagingPolicy) -> Result<Vec<(String, BranchId)>, Error> {
        Ok(self.session()?.branches().list(&policy.scope())?)
    }

    fn name_of(&self, policy: StagingPolicy, branch: BranchId) -> Result<String, Error> {
        let open = self.open_intakes(policy)?;
        let found = open.into_iter().find(|(_, b)| *b == branch);
        Ok(found.ok_or(Error::UnknownIntake)?.0)
    }

    /// Previews landing intake `branch` into `reviewer`'s current branch,
    /// including atomic closure of `branch`, so any approval seals the exact
    /// composed publication that [`Self::land`] commits.
    pub fn preview_land(
        &self,
        reviewer: &Session<P>,
        branch: BranchId,
    ) -> Result<ConflictReview<P>, Error> {
        Ok(reviewer
            .branches()
            .ref_transaction()?
            .close_merged_source(branch)
            .review(branch)?)
    }

    /// Merges intake `branch` of `policy` into the target, where `lander`'s
    /// session stands, by `review` and the plan `approval` approved,
    /// closing `branch` and recording the terminal intake disposition
    /// atomically in the same WAL frame. Refused with [`Error::UnknownIntake`]
    /// unless `lander` belongs to this home and its job's or delivery's record
    /// names `branch`.
    pub fn land(
        &self,
        policy: StagingPolicy,
        lander: &Session<P>,
        review: ConflictReview<P>,
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        let branch = review.source()?;
        let name = self.name_of(policy, branch)?;
        let recorded = self.recorded;
        let publication = lander
            .branches()
            .ref_transaction()?
            .close_merged_source(branch);
        let target = publication
            .target_in(&self.home)
            .ok_or(Error::UnknownIntake)?;
        if self.home.govern(|g| recorded(g, policy, &name, branch))?.0 != Some(target) {
            return Err(Error::UnknownIntake);
        }
        let distinct = approval.is_some_and(|a| a.approver() != lander.principal());
        if policy.require_quorum && !distinct {
            return Err(Error::QuorumRequired);
        }
        let publication = (self.on_land)(&self.home, publication, policy, &name, branch)?;
        publication.land(review, approval).map_err(|error| {
            if error.closed_effect().is_some() {
                Error::JobEnded
            } else {
                Error::Home(error)
            }
        })
    }

    /// Rejects intake `branch` of `policy`: `reviewer` (which must belong to
    /// this exact home and hold `Delete` on `branch`) deletes exact `branch`
    /// and settles the job disposition atomically in the same WAL frame.
    /// Refused with [`Error::UnknownIntake`] when `branch` is a job's intake
    /// and these are a webhook ingress's intakes, or the other way round:
    /// only its own host can settle its record.
    pub fn reject(
        &self,
        policy: StagingPolicy,
        reviewer: &Session<P>,
        branch: BranchId,
    ) -> Result<(), Error> {
        if reviewer
            .branches()
            .ref_transaction()?
            .target_in(&self.home)
            .is_none()
        {
            return Err(Error::UnknownIntake);
        }
        let name = self.name_of(policy, branch)?;
        (self.on_reject)(&self.home, reviewer, policy, &name, branch)
    }
}
