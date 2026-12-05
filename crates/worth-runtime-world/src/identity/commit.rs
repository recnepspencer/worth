use super::RuntimeWorldOwnerIdentity;
use worth_foundational::facade::{DurableCompositeCommitIdentity, RecordedCommitIdentity};

/// Owner-issued occurrence identity of one immutable composite commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CompositeCommitIdentity {
    owner: RuntimeWorldOwnerIdentity,
    ordinal: u64,
}

impl From<CompositeCommitIdentity> for RecordedCommitIdentity {
    fn from(commit: CompositeCommitIdentity) -> Self {
        match commit.owner.durable() {
            Some(owner) => Self::Home(DurableCompositeCommitIdentity::from_recorded(
                owner,
                commit.ordinal,
            )),
            None => Self::Memory {
                owner: commit.owner.get(),
                ordinal: commit.ordinal,
            },
        }
    }
}

impl CompositeCommitIdentity {
    pub(crate) const fn issued(owner: RuntimeWorldOwnerIdentity, ordinal: u64) -> Self {
        Self { owner, ordinal }
    }

    pub const fn owner_identity(&self) -> RuntimeWorldOwnerIdentity {
        self.owner
    }

    /// Descriptive occurrence ordinal; this value cannot issue a commit.
    pub const fn ordinal(&self) -> u64 {
        self.ordinal
    }
}
