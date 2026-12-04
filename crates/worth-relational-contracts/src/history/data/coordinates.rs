use serde::{Deserialize, Serialize};

/// Identifies a committed occurrence within its Native history. This value is
/// descriptive and grants no read, mutation or history-disclosure authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CommitId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BranchId(pub String);

impl BranchId {
    /// New backing acquired by cloning this branch name.
    pub fn clone_allocation_bytes(&self) -> usize {
        worth_foundational::allocation_layout::copied_str_bytes(&self.0)
    }

    pub fn owned_retained_bytes(&self) -> usize {
        worth_foundational::allocation_layout::vec_bytes::<u8>(self.0.capacity())
            .expect("live branch name layout")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VersionGraphPolicy {
    CanonicalSerializedPublication,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryRetentionClass {
    Ephemeral,
    Durable,
    AuditGrade,
}
