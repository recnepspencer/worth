//! Reviewing, atomically landing (merge + close in one WAL frame), and
//! rejecting open intake branches.
use worth_query_decl::WorthProgram;
use worth_query_host::{Approval, BranchId, MergeResolutions, MergeReview, Receipt, Session};

use super::Intakes;
use crate::{Error, IntakeDisposition, StagingPolicy};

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
        resolutions: Option<&MergeResolutions<P>>,
    ) -> Result<MergeReview<P>, Error> {
        Ok(reviewer
            .branches()
            .ref_transaction()?
            .close_merged_source(branch)
            .preview_merge(branch, resolutions)?)
    }

    /// Merges intake `branch` of `policy` into the target, where `lander`'s
    /// session stands, by `resolutions` and the plan `approval` approved,
    /// and closes `branch` atomically in the same WAL frame. Refused with
    /// [`Error::UnknownIntake`] unless its job's or delivery's record names it.
    /// The target's protection decides the merge at its fence; a policy
    /// requiring a quorum also refuses, before anything moves, unless a
    /// principal other than the lander approved the plan.
    pub fn land(
        &self,
        policy: StagingPolicy,
        lander: &Session<P>,
        (branch, resolutions): (BranchId, Option<&MergeResolutions<P>>),
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        let name = self.name_of(policy, branch)?;
        let recorded = self.recorded;
        let publication = lander
            .branches()
            .ref_transaction()?
            .close_merged_source(branch);
        let target = publication
            .target_in(&self.home)
            .ok_or(Error::UnknownIntake)?;
        if self.home.govern(|g| recorded(g, policy, &name, branch))? != Some(target) {
            return Err(Error::UnknownIntake);
        }
        let distinct = approval.is_some_and(|a| a.approver() != lander.principal());
        if policy.require_quorum && !distinct {
            return Err(Error::QuorumRequired);
        }
        let digest = approval.map(Approval::digest);
        let receipt = publication.merge(branch, resolutions, digest, approval)?;
        let merge_commit = match receipt.commit() {
            Some(commit) => commit,
            None => lander.durable_expected_head()?.head(),
        };
        (self.settled)(
            &self.home,
            policy,
            &name,
            branch,
            IntakeDisposition::Landed {
                intake_id: branch,
                merge_commit,
            },
        )?;
        Ok(receipt)
    }

    /// Rejects intake `branch` of `policy`: `reviewer` deletes it, as a
    /// principal holding `Delete` on it, which a `Delete` grant on the target
    /// carries into every intake. Nothing of it reaches the target; one its
    /// record does not name yet never will, its agent's grant gone with it.
    pub fn reject(
        &self,
        policy: StagingPolicy,
        reviewer: &Session<P>,
        branch: BranchId,
    ) -> Result<(), Error> {
        let name = self.name_of(policy, branch)?;
        reviewer.branches().delete(&name)?;
        (self.settled)(
            &self.home,
            policy,
            &name,
            branch,
            IntakeDisposition::Rejected { intake_id: branch },
        )
    }
}
