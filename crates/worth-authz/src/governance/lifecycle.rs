//! Admitting the branch-ref operations that are neither writes nor merges:
//! deleting a branch and forking one from it.

use worth_id::{BranchId, EntityId};

use super::branch::require_unprotected;
use super::merge::require_on_branch;
use super::{BranchAuthorization, BranchOperation, BranchProtection};
use crate::facts::{Ability, FactReader};
use crate::rebac::Audience;
use crate::Error;

impl BranchAuthorization {
    /// Admits `actor` deleting its audience's branch, or refuses it: an
    /// active actor, a branch whose `protection` does not forbid deletion,
    /// and delete on the branch. Delete alone suffices: no merge or
    /// protect right stands in for it, and it stands in for neither.
    pub fn authorize_delete(
        &self,
        facts: &dyn FactReader,
        actor: Audience,
        protection: BranchProtection,
    ) -> Result<BranchAdmission, Error> {
        let delete = (BranchOperation::Delete, Ability::Delete);
        self.authorize_ref_operation(facts, actor, protection, delete)
    }

    /// Admits `actor` forking a new branch from its audience's branch, or
    /// refuses it: an active actor, a branch whose `protection` does not
    /// forbid forking, and fork on the branch. Fork alone suffices: forking
    /// discloses no row, since what the fork shows each reader is decided
    /// by that reader's data grants.
    pub fn authorize_branch_from(
        &self,
        facts: &dyn FactReader,
        actor: Audience,
        protection: BranchProtection,
    ) -> Result<BranchAdmission, Error> {
        let fork = (BranchOperation::BranchFrom, Ability::Fork);
        self.authorize_ref_operation(facts, actor, protection, fork)
    }

    fn authorize_ref_operation(
        &self,
        facts: &dyn FactReader,
        actor: Audience,
        protection: BranchProtection,
        (operation, needed): (BranchOperation, Ability),
    ) -> Result<BranchAdmission, Error> {
        let access = self.active_access(facts, actor)?;
        let branch = actor.branch();
        require_unprotected(protection, operation, branch)?;
        require_on_branch(&access, needed, branch)?;
        Ok(BranchAdmission {
            actor: actor.principal(),
            branch,
            operation,
        })
    }
}

/// A branch-ref operation the policy admitted. It records the decision; it
/// carries no authority to move a ref.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BranchAdmission {
    actor: EntityId,
    branch: BranchId,
    operation: BranchOperation,
}

impl BranchAdmission {
    pub fn actor(&self) -> EntityId {
        self.actor
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    pub fn operation(&self) -> BranchOperation {
        self.operation
    }
}
