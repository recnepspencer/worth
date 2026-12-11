//! A branch's protection settings, as its branch ref records them.

use worth_id::BranchId;

use super::BranchPolicyId;
use crate::rebac::{Decision, DenialReason};
use crate::Error;

/// What a branch demands beyond ordinary rights.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct BranchProtection {
    forbid_direct_writes: bool,
    require_distinct_approver: bool,
    forbid_delete: bool,
    forbid_merge_as_source: bool,
    forbid_merge_into: bool,
    forbid_branch_from: bool,
    share_workspace: bool,
    policy: Option<BranchPolicyId>,
}

/// An operation on a branch that its protection may forbid outright.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum BranchOperation {
    /// Writing rows on the branch without a merge.
    DirectWrite,
    /// Deleting the branch ref.
    Delete,
    /// Merging the branch into another one.
    MergeAsSource,
    /// Merging another branch into this one.
    MergeInto,
    /// Forking a new branch from this one.
    BranchFrom,
}

/// One requirement a [`BranchProtection`] holds, named to lift it with
/// [`BranchProtection::without`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ProtectionRule {
    /// The operation is forbidden outright.
    Forbid(BranchOperation),
    /// Every merge needs an approver other than the merging principal.
    DistinctApprover,
    /// The branch is a shared workspace.
    SharedWorkspace,
    /// A branch policy decides every movement.
    Policy,
}

impl BranchProtection {
    /// This protection with `rule` lifted and every other requirement
    /// kept, a governing policy included.
    #[must_use]
    pub const fn without(mut self, rule: ProtectionRule) -> Self {
        match rule {
            ProtectionRule::Forbid(BranchOperation::DirectWrite) => {
                self.forbid_direct_writes = false
            }
            ProtectionRule::Forbid(BranchOperation::Delete) => self.forbid_delete = false,
            ProtectionRule::Forbid(BranchOperation::MergeAsSource) => {
                self.forbid_merge_as_source = false;
            }
            ProtectionRule::Forbid(BranchOperation::MergeInto) => self.forbid_merge_into = false,
            ProtectionRule::Forbid(BranchOperation::BranchFrom) => self.forbid_branch_from = false,
            ProtectionRule::DistinctApprover => self.require_distinct_approver = false,
            ProtectionRule::SharedWorkspace => self.share_workspace = false,
            ProtectionRule::Policy => self.policy = None,
        }
        self
    }

    /// No protection: rights alone decide.
    pub const fn open() -> Self {
        Self {
            forbid_direct_writes: false,
            require_distinct_approver: false,
            forbid_delete: false,
            forbid_merge_as_source: false,
            forbid_merge_into: false,
            forbid_branch_from: false,
            share_workspace: false,
            policy: None,
        }
    }

    /// Changes land only by merge; direct writes are refused.
    #[must_use]
    pub const fn forbid_direct_writes(mut self) -> Self {
        self.forbid_direct_writes = true;
        self
    }

    /// Every merge needs an approver other than the merging principal.
    #[must_use]
    pub const fn require_distinct_approver(mut self) -> Self {
        self.require_distinct_approver = true;
        self
    }

    /// The branch ref cannot be deleted.
    #[must_use]
    pub const fn forbid_delete(mut self) -> Self {
        self.forbid_delete = true;
        self
    }

    /// The branch never merges into another branch, so what it holds (such
    /// as a control plane) cannot leak into one by merge.
    #[must_use]
    pub const fn forbid_merge_as_source(mut self) -> Self {
        self.forbid_merge_as_source = true;
        self
    }

    /// No other branch merges into this one.
    #[must_use]
    pub const fn forbid_merge_into(mut self) -> Self {
        self.forbid_merge_into = true;
        self
    }

    /// No branch can be forked from this one.
    #[must_use]
    pub const fn forbid_branch_from(mut self) -> Self {
        self.forbid_branch_from = true;
        self
    }

    /// The branch is a workspace other principals share rather than one
    /// principal's private one. Authorization records the setting for the
    /// branch ref; it decides nothing from it.
    #[must_use]
    pub const fn share_workspace(mut self) -> Self {
        self.share_workspace = true;
        self
    }

    /// Every movement of the branch is decided by the program's branch
    /// policy `policy`: its quality gates and its approval rules.
    #[must_use]
    pub const fn governed_by(mut self, policy: BranchPolicyId) -> Self {
        self.policy = Some(policy);
        self
    }

    /// The branch policy deciding every movement of the branch, if any.
    pub const fn policy(self) -> Option<BranchPolicyId> {
        self.policy
    }

    pub const fn forbids_direct_writes(self) -> bool {
        self.forbid_direct_writes
    }

    pub const fn requires_distinct_approver(self) -> bool {
        self.require_distinct_approver
    }

    pub const fn forbids_delete(self) -> bool {
        self.forbid_delete
    }

    pub const fn forbids_merge_as_source(self) -> bool {
        self.forbid_merge_as_source
    }

    pub const fn forbids_merge_into(self) -> bool {
        self.forbid_merge_into
    }

    pub const fn forbids_branch_from(self) -> bool {
        self.forbid_branch_from
    }

    pub const fn shares_workspace(self) -> bool {
        self.share_workspace
    }

    /// Whether the protection alone admits `operation` on this branch; rights
    /// are decided separately and cannot override a refusal.
    pub const fn decide(self, operation: BranchOperation) -> Decision {
        let (forbidden, reason) = match operation {
            BranchOperation::DirectWrite => (
                self.forbid_direct_writes,
                DenialReason::DirectWriteForbidden,
            ),
            BranchOperation::Delete => (self.forbid_delete, DenialReason::DeleteForbidden),
            BranchOperation::MergeAsSource => (
                self.forbid_merge_as_source,
                DenialReason::MergeAsSourceForbidden,
            ),
            BranchOperation::MergeInto => {
                (self.forbid_merge_into, DenialReason::MergeIntoForbidden)
            }
            BranchOperation::BranchFrom => {
                (self.forbid_branch_from, DenialReason::BranchFromForbidden)
            }
        };
        if forbidden {
            Decision::Denied(reason)
        } else {
            Decision::Allowed
        }
    }

    /// Refuses `operation` on `branch` when this protection forbids it,
    /// with the refusal naming that operation: the one mapping from a
    /// protection's verdict to its error, whichever door decides it.
    pub fn require(self, operation: BranchOperation, branch: BranchId) -> Result<(), Error> {
        if self.decide(operation).is_allowed() {
            return Ok(());
        }
        Err(match operation {
            BranchOperation::DirectWrite => Error::DirectWriteForbidden { branch },
            BranchOperation::Delete => Error::DeleteForbidden { branch },
            BranchOperation::MergeAsSource => Error::MergeAsSourceForbidden { branch },
            BranchOperation::MergeInto => Error::MergeIntoForbidden { branch },
            BranchOperation::BranchFrom => Error::BranchFromForbidden { branch },
        })
    }
}
