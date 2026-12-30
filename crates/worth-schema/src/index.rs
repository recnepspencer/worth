//! Index declarations. Every index is a derived structure fed by row changes.

use crate::{AspectDecl, Error};
use std::collections::BTreeMap;
use worth_id::SchemaAspectId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexDecl {
    /// One measured contribution per live child. The schema owns the output.
    Reduction {
        aspect: SchemaAspectId,
        unit: &'static str,
    },
    /// Entities ordered by one field of an aspect.
    Ordered {
        aspect: SchemaAspectId,
        field: usize,
    },
    /// A hierarchical-grid spatial index over an aspect whose first six
    /// fields are `Int` box corners `min x, y, z, max x, y, z`.
    Spatial { aspect: SchemaAspectId },
    /// A scope-partitioned BM25 corpus over one `Text` field, or over the
    /// text the aspect's `Extractor` yields.
    Text {
        aspect: SchemaAspectId,
        field: usize,
    },
    /// Closed intervals from field `low` to field `high` of an aspect, each
    /// found by any point it contains.
    Interval {
        aspect: SchemaAspectId,
        low: usize,
        high: usize,
    },
    /// Posting lists of every key a row yields: each of its field values,
    /// or the keys the aspect's `Extractor` yields.
    Multikey { aspect: SchemaAspectId },
}

impl IndexDecl {
    /// Only predicates available in ordered edits have a prefix root.
    pub fn probeable(&self) -> bool {
        matches!(
            self,
            Self::Reduction { .. }
                | Self::Ordered { .. }
                | Self::Multikey { .. }
                | Self::Interval { .. }
                | Self::Spatial { .. }
        )
    }

    pub fn aspect(&self) -> SchemaAspectId {
        match *self {
            Self::Reduction { aspect, .. }
            | Self::Ordered { aspect, .. }
            | Self::Spatial { aspect }
            | Self::Text { aspect, .. }
            | Self::Interval { aspect, .. }
            | Self::Multikey { aspect } => aspect,
        }
    }
}

pub fn validate_indexes(
    indexes: &[IndexDecl],
    aspects: &BTreeMap<SchemaAspectId, AspectDecl>,
) -> Result<(), Error> {
    let aspect = |id: &SchemaAspectId| aspects.get(id).ok_or(Error::UnknownAspect(*id));
    for index in indexes {
        let decl = aspect(&index.aspect())?;
        let fits = match *index {
            IndexDecl::Ordered { field, .. } | IndexDecl::Text { field, .. } => {
                field < decl.width()
            }
            IndexDecl::Reduction { .. } => decl.width() >= 3,
            IndexDecl::Spatial { .. } if decl.spatial_partition().is_some() => {
                decl.width() == 7 && decl.index_sources().len() == 2
            }
            IndexDecl::Spatial { .. } => decl.width() >= 6,
            IndexDecl::Multikey { .. } => decl.width() >= 1,
            IndexDecl::Interval { low, high, .. } => low < decl.width() && high < decl.width(),
        };
        if !fits {
            return Err(Error::Schema(
                "an index names fields its aspect does not have",
            ));
        }
    }
    Ok(())
}
