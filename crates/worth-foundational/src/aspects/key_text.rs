//! The immutable text of an aspect or field key.
//!
//! Keys are cloned into locators, masks, paths and canonical entries many
//! times per operation; sharing one immutable buffer makes each clone a
//! reference-count increment. Equality, ordering, hashing and the serialized
//! form are exactly those of the text.
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::allocation_visitor::{
    FoundationalAllocationKind, FoundationalAllocationObservation, FoundationalAllocationVisitor,
};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct KeyText(Arc<str>);

/// Debug spells the text itself, as the owning keys' `String` did.
impl std::fmt::Debug for KeyText {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*self.0, formatter)
    }
}

impl KeyText {
    /// A nonblank name without whitespace.
    pub(crate) fn new(value: impl Into<String>) -> Option<Self> {
        let value = value.into();
        if value.trim().is_empty() || value.contains(char::is_whitespace) {
            None
        } else {
            Some(Self(Arc::from(value)))
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// Bytes of the shared text allocation, counts and padding included.
    pub(crate) fn owned_retained_bytes(&self) -> usize {
        Self::decoded_retained_bytes(self.0.len()).expect("live Arc text layout")
    }

    pub(crate) fn decoded_retained_bytes(text_length: usize) -> Option<usize> {
        crate::allocation_layout::arc_str_bytes(text_length)
    }

    pub(crate) fn clone_allocation_bytes(&self) -> usize {
        0 // Cloning the Arc retains its existing text allocation.
    }

    /// Whether both keys hold the same text allocation.
    pub(crate) fn shares_allocation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Reports the shared text allocation; it is unique only when this owner
    /// is unique and no other key shares the text. `owner_birth_seq` applies
    /// only when `strong_count == 1` so a shared `Arc<str>` created before a
    /// watermark is never falsely marked newly born by a later container.
    pub(crate) fn visit_allocation(
        &self,
        unique: bool,
        owner_birth_seq: Option<u64>,
        kind: FoundationalAllocationKind,
        visitor: &mut dyn FoundationalAllocationVisitor,
    ) {
        let strong_count = Arc::strong_count(&self.0);
        visitor.visit(FoundationalAllocationObservation {
            id: super::allocation_visitor::ptr_id(Arc::as_ptr(&self.0)),
            bytes: self.owned_retained_bytes() as u64,
            unique: unique && strong_count == 1,
            strong_count,
            birth_seq: (strong_count == 1).then_some(owner_birth_seq).flatten(),
            kind,
        });
    }
}
