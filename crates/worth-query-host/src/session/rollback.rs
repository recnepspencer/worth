//! A rollback is a reviewed merge of exactly one attributed revert.
use super::branches::{fork_named, SessionBranches};
use crate::diagnostics::TransactionKind;
use crate::home::{BranchName, RecordTxn};
use crate::Error;
use worth_authz::Ability;
use worth_id::{BranchId, CommitId};
use worth_merge::MergePlanDigest;
use worth_relational::{DurabilityPolicy, ForkGrantCeiling, ForkProtection, Receipt, Resolutions};

impl<P> SessionBranches<'_, P> {
    /// Fork the captured target and revert a merge on its first-parent
    /// history. A fork interrupted before completion can only be discarded.
    pub fn prepare_undo_merge(&self, merged: CommitId, name: &str) -> Result<BranchId, Error> {
        let target = self.session.branch()?;
        self.require(target, Ability::Enter)?;
        self.require(target, Ability::Fork)?;
        let core = self.core();
        let reader = self.session.reader();
        let protection = core.program.protection_for(name);
        let proposal = fork_named(
            core,
            (target, reader.principal()),
            ForkProtection::UndoMerge(protection, reader, merged),
            name,
            DurabilityPolicy::PowerLossDurable,
            ForkGrantCeiling::inherit_all(),
        )?;
        let receipt = core
            .rel
            .prepare_revert(proposal, target, merged, reader, |edit| {
                BranchName {
                    name: name.to_owned(),
                    branch: proposal,
                }
                .forget(&mut RecordTxn::new(edit))
            })?;
        core.announce(
            (TransactionKind::Revert, reader.principal()),
            proposal,
            &receipt,
        )?;
        Ok(proposal)
    }

    /// Land the reviewed rollback. An identical retry returns the recorded
    /// commit without publishing again while it remains on the target line.
    pub fn undo_merge(
        &self,
        merged: CommitId,
        proposal: BranchId,
        resolutions: &Resolutions,
        expected: MergePlanDigest,
    ) -> Result<Receipt, Error> {
        let target = self.session.branch()?;
        self.require(target, Ability::Merge)?;
        self.require(proposal, Ability::Enter)?;
        let reader = self.session.reader();
        let core = self.core();
        let receipt = core
            .rel
            .undo_merge((target, proposal), merged, reader, resolutions, expected)
            .map_err(review_error)?;
        if receipt.changed() {
            core.announce(
                (TransactionKind::Merge, reader.principal()),
                target,
                &receipt,
            )?;
        }
        Ok(receipt)
    }
}

fn review_error(error: worth_relational::Error) -> Error {
    if matches!(error, worth_relational::Error::MergePlanChanged) {
        Error::ReviewChanged
    } else {
        error.into()
    }
}
