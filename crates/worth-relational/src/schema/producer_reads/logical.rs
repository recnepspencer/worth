//! Overlay produced aspects on the stored rows of a scan.
use std::sync::Arc;

use worth_id::SchemaAspectId;

use crate::rows::{aspect_of, EntityBundle, RowKey, RowVersion, StoredCell};

/// The logical rows of a scan in key order. A produced aspect of an entity
/// follows the entity's bundle in the scan and stands in place of the
/// bundle's own row of that aspect, so the bundle is held back until every
/// aspect produced for its entity has been seen.
#[derive(Default)]
pub(super) struct LogicalRows {
    held: Option<(RowKey, Arc<EntityBundle>)>,
    produced: Vec<(SchemaAspectId, StoredCell)>,
}

impl LogicalRows {
    pub(super) fn push(
        &mut self,
        key: &RowKey,
        row: &RowVersion,
        each: &mut dyn FnMut(&RowKey, &StoredCell),
    ) {
        match row {
            RowVersion::Cell { cell, .. }
                if key.bundled()
                    && self
                        .held
                        .as_ref()
                        .is_some_and(|(entry, _)| *entry == key.physical()) =>
            {
                self.produced.push((key.aspect(), cell.clone()));
            }
            RowVersion::Cell { cell, .. } => {
                self.flush(each);
                each(key, cell);
            }
            RowVersion::Bundle(bundle) => {
                self.flush(each);
                self.held = Some((*key, Arc::clone(bundle)));
            }
        }
    }

    /// Shows the held bundle's aspects, each produced one in its place.
    pub(super) fn flush(&mut self, each: &mut dyn FnMut(&RowKey, &StoredCell)) {
        let Some((entry, bundle)) = self.held.take() else {
            return;
        };
        let mut produced = std::mem::take(&mut self.produced).into_iter().peekable();
        for (aspect, atom) in bundle.atoms() {
            while let Some((made, cell)) = produced.next_if(|(made, _)| *made < aspect) {
                each(&aspect_of(&entry, made), &cell);
            }
            match produced.next_if(|(made, _)| *made == aspect) {
                Some((_, cell)) => each(&aspect_of(&entry, aspect), &cell),
                None => each(&aspect_of(&entry, aspect), atom.cell()),
            }
        }
        for (made, cell) in produced {
            each(&aspect_of(&entry, made), &cell);
        }
    }
}
