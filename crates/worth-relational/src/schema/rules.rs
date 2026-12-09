//! Row rules beyond the graph laws: unique keys, exclusive aspect groups and
//! single-row business invariants.

use std::sync::Arc;

use worth_id::SchemaAspectId;
use worth_value::Value;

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

/// A check over one row's fields.
pub type RowPredicate = Arc<dyn Fn(&[Value]) -> bool + Send + Sync>;

/// A named invariant every row of `aspect` must satisfy.
#[derive(Clone)]
pub struct InvariantDecl {
    pub(crate) name: &'static str,
    pub(crate) aspect: SchemaAspectId,
    pub(crate) holds: RowPredicate,
}

impl InvariantDecl {
    pub fn new(
        name: &'static str,
        aspect: SchemaAspectId,
        holds: impl Fn(&[Value]) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            name,
            aspect,
            holds: Arc::new(holds),
        }
    }
}
