//! A merge conflict's public subject and the entity a reviewer sees.

use worth_id::{EntityId, SchemaAspectId};

use super::merge::{subject, Side};
use crate::naming::{is_lineage_row, Record};
use crate::rows::{RowKey, RowSpace};
use crate::Error;

/// Why one key could not merge on its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConflictKind {
    /// Both sides changed the row to different values.
    BothModified,
    /// Divergent placements, or a cluster change concurrent with an edit.
    PlacementConflict,
    /// One side changed the row, the other deleted it.
    ModifyDelete,
    /// The counter's merged value leaves its declared range.
    CounterOutOfRange,
    /// Two incompatible lineage changes of one persistent name.
    Naming,
    /// Both sides birthed one persistent name on different holders.
    OccurrenceCollision,
    /// Two live names claim one holder; resolving by side keeps the name
    /// that side gave it and retires the other.
    HolderCollision,
    /// The merged rows break a graph law or row rule.
    Law,
    /// The merge bases disagree on the row's outcome (a criss-cross
    /// history), so no single base decides it.
    BasesDisagree,
    /// The source changed a manual field: only an explicit resolution
    /// merges it.
    Manual,
}

/// One unresolved merge conflict.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MergeConflict {
    pub(crate) key: RowKey,
    pub(crate) kind: ConflictKind,
    holder: Option<EntityId>,
    edited: Option<Side>,
}

impl MergeConflict {
    pub fn row_key(&self) -> RowKey {
        self.key
    }
    pub fn new(key: RowKey, kind: ConflictKind) -> Self {
        Self {
            key,
            kind,
            holder: None,
            edited: None,
        }
    }

    /// Bind the displayed entity only after the preview has decided
    /// visibility. A digest key has no entity bits to present to a reader.
    pub fn identify(&mut self, sides: [&RowSpace; 2]) -> Result<(), Error> {
        if matches!(self.kind, ConflictKind::ModifyDelete | ConflictKind::Manual)
            && (self.key.bundled() || self.key == crate::rows::directory_key(self.entity()))
        {
            let [target, source] = sides;
            self.edited = match (
                target.placement(self.entity())?,
                source.placement(self.entity())?,
            ) {
                (Some(_), None) => Some(Side::Target),
                (None, Some(_)) => Some(Side::Source),
                _ => None,
            };
        }
        if is_lineage_row(&self.key) {
            for side in sides {
                if let Some(row) = side.get(&self.key)? {
                    let holder = Record::decode(row.cell())?.state.holder();
                    self.holder = holder.entities().first().copied();
                    break;
                }
            }
        }
        Ok(())
    }

    /// A naming conflict identifies the target holder (or the source
    /// holder when absent on the target). The resolution subject remains
    /// the persistent name, independent of the holder.
    pub fn entity(&self) -> EntityId {
        self.holder.unwrap_or_else(|| self.key.entity())
    }

    /// Which head still places this entity in an edit/delete dispute.
    /// Clearing an optional aspect on a live entity is not a deletion.
    pub fn edited_side(&self) -> Option<Side> {
        self.edited
    }

    pub fn aspect(&self) -> SchemaAspectId {
        self.key.aspect()
    }

    pub fn kind(&self) -> ConflictKind {
        self.kind
    }

    /// The subject a merge plan resolves this conflict by.
    pub fn subject(&self) -> Vec<u8> {
        subject(&self.key)
    }
}
