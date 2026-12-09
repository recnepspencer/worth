//! Index declarations. Every index is a derived structure fed by row changes.

use worth_id::SchemaAspectId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexDecl {
    /// Entities ordered by one field of an aspect.
    Ordered {
        aspect: SchemaAspectId,
        field: usize,
    },
    /// A hierarchical-grid spatial index over an aspect whose first six
    /// fields are `Int` box corners `min x, y, z, max x, y, z`.
    Spatial { aspect: SchemaAspectId },
    /// A scope-partitioned BM25 corpus over one `Text` field.
    Text {
        aspect: SchemaAspectId,
        field: usize,
    },
    /// A dense per-cluster arena of an aspect's `Int` fields, by entity slot.
    Arena { aspect: SchemaAspectId },
}

impl IndexDecl {
    pub fn aspect(&self) -> SchemaAspectId {
        match *self {
            Self::Ordered { aspect, .. }
            | Self::Spatial { aspect }
            | Self::Text { aspect, .. }
            | Self::Arena { aspect } => aspect,
        }
    }
}
