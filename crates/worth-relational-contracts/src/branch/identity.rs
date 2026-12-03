use crate::history::data::coordinates::BranchId;

/// Typed denial for owner identity lookup. This is not a transaction-binding
/// denial and cannot admit a fork or transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationalBranchIdentityDenial {
    ForeignRuntime {
        expected_runtime_instance_id: u64,
        actual_runtime_instance_id: u64,
    },
    UnknownBranch(BranchId),
    IdentityMismatch,
}

impl std::fmt::Display for RelationalBranchIdentityDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let summary = match self {
            Self::ForeignRuntime { .. } => "branch belongs to another Relational runtime",
            Self::UnknownBranch(_) => "branch is unknown to the Relational runtime",
            Self::IdentityMismatch => "Relational branch identity does not match",
        };
        output.write_str(summary)
    }
}

impl std::error::Error for RelationalBranchIdentityDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

/// Runtime-affine owner identity for a relational branch. Clones share the
/// branch name; equality, order and hash are the name's.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelationalBranchIdentity {
    runtime_instance_id: u64,
    branch_id: std::sync::Arc<BranchId>,
}

impl RelationalBranchIdentity {
    pub const fn runtime_instance_id(&self) -> u64 {
        self.runtime_instance_id
    }

    pub fn branch_id(&self) -> &BranchId {
        &self.branch_id
    }

    /// The branch name this identity shares with its clones.
    pub fn shared_branch_id(&self) -> &std::sync::Arc<BranchId> {
        &self.branch_id
    }
}

/// Operations used by the Relational owners.
pub trait RelationalBranchIdentityOwnerPort: Sized {
    fn new(runtime_instance_id: u64, branch_id: BranchId) -> Self;
    fn rebind(&self, runtime_instance_id: u64) -> Self;
}

impl RelationalBranchIdentityOwnerPort for RelationalBranchIdentity {
    fn new(runtime_instance_id: u64, branch_id: BranchId) -> Self {
        Self {
            runtime_instance_id,
            branch_id: std::sync::Arc::new(branch_id),
        }
    }

    fn rebind(&self, runtime_instance_id: u64) -> Self {
        Self {
            runtime_instance_id,
            branch_id: std::sync::Arc::clone(&self.branch_id),
        }
    }
}
