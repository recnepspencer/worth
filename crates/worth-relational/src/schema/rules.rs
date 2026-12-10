//! Unique keys: one field of one aspect unique per disclosure scope, or
//! across the whole branch. Scoped business invariants live beside them in
//! [`invariant`](super::invariant).

use worth_id::SchemaAspectId;

/// One field of one aspect is unique: per disclosure scope by default, or
/// across the whole branch when declared global.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UniqueDecl {
    pub(crate) aspect: SchemaAspectId,
    pub(crate) field: usize,
    pub(crate) global: bool,
}

impl UniqueDecl {
    pub fn new(aspect: SchemaAspectId, field: usize) -> Self {
        Self {
            aspect,
            field,
            global: false,
        }
    }

    pub fn global(mut self) -> Self {
        self.global = true;
        self
    }
}
