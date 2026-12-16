//! A producer's output as it is stored, and the long fields a producer
//! reads: an output is classified once as it is returned, and an input's
//! long field is loaded from its blob only when the producer reads it.

use std::sync::Arc;

use worth_value::Value;

use super::{DerivedReads, Unproduced};
use crate::rows::StoredCell;
use crate::schema::DerivedOutput;

/// A producer's output as the graph, its pages and its deltas hold it:
/// classified once as it is returned, so a long field is its reference
/// wherever the output is kept.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum StoredDerivedOutput {
    Inline(StoredCell),
    Absent,
}

impl StoredDerivedOutput {
    pub(super) fn classify(output: DerivedOutput) -> Result<Self, crate::Error> {
        match output {
            DerivedOutput::Inline(fields) => StoredCell::from_values(fields).map(Self::Inline),
            DerivedOutput::Absent => Ok(Self::Absent),
        }
    }

    /// The fields an output row holds.
    pub(crate) fn cell(&self) -> Option<&StoredCell> {
        match self {
            Self::Inline(fields) => Some(fields),
            Self::Absent => None,
        }
    }
}

impl DerivedReads<'_, '_> {
    /// The values of `cell`, each spilled field read from its blob.
    pub(super) fn values(&mut self, cell: &StoredCell) -> Result<Arc<[Value]>, Unproduced> {
        cell.materialize(self.pages)
            .map_err(|error| self.unread(error))
    }

    pub(super) fn unread(&mut self, error: crate::Error) -> Unproduced {
        if let crate::Error::Store(fault) = error {
            self.unavailable(Arc::new(fault))
        } else {
            Unproduced::refused("a spilled producer input differs from its reference")
        }
    }
}
