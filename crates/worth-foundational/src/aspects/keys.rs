use serde::{Deserialize, Serialize};

use super::key_text::KeyText;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AspectKey(KeyText);

impl AspectKey {
    pub fn new(value: impl Into<String>) -> Option<Self> {
        KeyText::new(value).map(Self)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn owned_retained_bytes(&self) -> usize {
        self.0.owned_retained_bytes()
    }

    /// Retained payload when decoding a key of this UTF-8 byte length.
    pub fn decoded_retained_bytes(text_length: usize) -> Option<usize> {
        KeyText::decoded_retained_bytes(text_length)
    }

    pub(crate) fn clone_allocation_bytes(&self) -> usize {
        self.0.clone_allocation_bytes()
    }

    /// Whether both keys hold the same text allocation.
    pub(crate) fn shares_text_allocation(&self, other: &Self) -> bool {
        self.0.shares_allocation(&other.0)
    }

    pub(crate) fn visit_allocations(
        &self,
        unique: bool,
        owner_birth_seq: Option<u64>,
        kind: crate::aspects::FoundationalAllocationKind,
        visitor: &mut dyn crate::aspects::FoundationalAllocationVisitor,
    ) {
        self.0
            .visit_allocation(unique, owner_birth_seq, kind, visitor);
    }
}
