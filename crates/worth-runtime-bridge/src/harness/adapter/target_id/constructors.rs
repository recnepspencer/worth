use super::BridgeHarnessTargetId;
use crate::facade::{TruthBranchIdentity, TruthCommitIdentity};

impl BridgeHarnessTargetId {
    pub fn committed_route(commit_identity: TruthCommitIdentity) -> Self {
        Self::CommittedRoute { commit_identity }
    }

    pub fn historical_commit(
        branch_identity: TruthBranchIdentity,
        commit_identity: TruthCommitIdentity,
    ) -> Self {
        Self::HistoricalCommit {
            branch_identity,
            commit_identity,
        }
    }

    pub fn branch_head(branch_identity: TruthBranchIdentity) -> Self {
        Self::BranchHead { branch_identity }
    }
}
