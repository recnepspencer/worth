//! Recorded product heads preserve whether their owner ever claimed durability.
use super::{
    DurableCompositeCommitIdentity, DurableProductBranchNameDenial, DurableProductBranchReference,
};

/// Descriptive commit data. Only the Directory variant carries a durable coordinate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecordedCommitIdentity {
    Home(DurableCompositeCommitIdentity),
    /// Valid within the originating Memory Home's process.
    Memory {
        owner: u64,
        ordinal: u64,
    },
}

impl From<DurableCompositeCommitIdentity> for RecordedCommitIdentity {
    fn from(commit: DurableCompositeCommitIdentity) -> Self {
        Self::Home(commit)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RecordedProductBranchReference {
    Home(DurableProductBranchReference),
    Memory(MemoryProductBranchReference),
}

/// A descriptive memory-frame address. It deliberately is not DurableIdentity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemoryProductBranchReference {
    owner: u64,
    branch: String,
    incarnation: u64,
    generation: u64,
    commit: u64,
}

impl MemoryProductBranchReference {
    pub fn from_observed(
        owner: u64,
        branch: String,
        incarnation: u64,
        generation: u64,
        commit: u64,
    ) -> Result<Self, DurableProductBranchNameDenial> {
        super::branch::validate_name(&branch)?;
        Ok(Self {
            owner,
            branch,
            incarnation,
            generation,
            commit,
        })
    }
    pub const fn owner(&self) -> u64 {
        self.owner
    }
    pub fn branch(&self) -> &str {
        &self.branch
    }
    pub const fn incarnation(&self) -> u64 {
        self.incarnation
    }
    pub const fn generation(&self) -> u64 {
        self.generation
    }
    pub const fn selected_commit(&self) -> u64 {
        self.commit
    }
}

impl RecordedProductBranchReference {
    pub const fn selected_commit(&self) -> RecordedCommitIdentity {
        match self {
            Self::Home(value) => RecordedCommitIdentity::Home(value.selected_commit()),
            Self::Memory(value) => RecordedCommitIdentity::Memory {
                owner: value.owner(),
                ordinal: value.selected_commit(),
            },
        }
    }

    pub fn durable(&self) -> Option<&DurableProductBranchReference> {
        match self {
            Self::Home(value) => Some(value),
            Self::Memory(_) => None,
        }
    }
    pub fn memory(&self) -> Option<&MemoryProductBranchReference> {
        match self {
            Self::Home(_) => None,
            Self::Memory(value) => Some(value),
        }
    }
}
