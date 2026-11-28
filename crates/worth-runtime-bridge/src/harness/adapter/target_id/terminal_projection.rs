use std::fmt;

use super::BridgeHarnessTargetId;

impl BridgeHarnessTargetId {
    pub(crate) fn as_external_target(&self) -> String {
        match self {
            Self::CommittedRoute { commit_identity } => {
                commit_identity.canonical_label().to_owned()
            }
            Self::HistoricalCommit {
                branch_identity,
                commit_identity,
            } => format!(
                "history-commit:{}:{}",
                branch_identity.canonical_label(),
                commit_identity.canonical_label()
            ),
            Self::BranchHead { branch_identity } => {
                format!("branch-head:{}", branch_identity.canonical_label())
            }
        }
    }
}

impl fmt::Display for BridgeHarnessTargetId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.as_external_target())
    }
}
