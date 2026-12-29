//! Stored producer inputs and outputs. Track placement once per entity,
//! materialize spilled fields on demand and classify each returned output.

use std::sync::Arc;

use worth_id::EntityId;
use worth_value::Value;

use super::{DerivedReads, Unproduced};
use crate::rows::{directory_key, DirectoryRow, StoredCell};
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
    /// One graph snapshot per evaluation. The first tracked directory read
    /// covers every use, including absence. Admission and rank checks belong
    /// to each caller and never follow from a cached placement.
    pub(super) fn placement(
        &mut self,
        entity: EntityId,
    ) -> Result<Option<DirectoryRow>, Unproduced> {
        let known = if entity == self.subject {
            self.subject_placement
        } else {
            self.remote_placements.get(&entity).copied()
        };
        if let Some(place) = known {
            return Ok(place);
        }
        let place = self
            .tracked(&directory_key(entity))?
            .map(|cell| DirectoryRow::decode(&cell))
            .transpose()
            .map_err(|_| Unproduced::refused("an entity directory row does not decode"))?;
        if entity == self.subject {
            self.subject_placement = Some(place);
        } else {
            self.remote_placements.insert(entity, place);
        }
        Ok(place)
    }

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
