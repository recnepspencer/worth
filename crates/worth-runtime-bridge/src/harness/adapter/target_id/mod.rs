mod constructors;
mod terminal_projection;

use crate::facade::{TruthBranchIdentity, TruthCommitIdentity};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BridgeHarnessTargetId {
    CommittedRoute {
        commit_identity: TruthCommitIdentity,
    },
    HistoricalCommit {
        branch_identity: TruthBranchIdentity,
        commit_identity: TruthCommitIdentity,
    },
    BranchHead {
        branch_identity: TruthBranchIdentity,
    },
}
