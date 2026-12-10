//! What a tier-one producer reads through: typed rows of the entities its
//! declaration reads, each read tracked by the spine as the exact
//! dependency it creates, so a commit re-evaluates only the outputs whose
//! reads it touched. A read of an entity the producer does not declare
//! refuses its commit.

use std::collections::BTreeMap;

use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{EntityRef, WorthEntity};
use worth_relational::{DerivedReads, Unproduced};
use worth_value::Value;

use crate::schema::EntityLayout;

/// The tracked reads of one producer evaluation.
pub struct ProducerReads<'p, 'r, 'g> {
    reads: &'p mut DerivedReads<'r, 'g>,
    layouts: &'p BTreeMap<TableId, EntityLayout>,
    producer: &'static str,
}

impl<'p, 'r, 'g> ProducerReads<'p, 'r, 'g> {
    pub(super) fn new(
        reads: &'p mut DerivedReads<'r, 'g>,
        layouts: &'p BTreeMap<TableId, EntityLayout>,
        producer: &'static str,
    ) -> Self {
        Self {
            reads,
            layouts,
            producer,
        }
    }

    /// The layout of `E`, refused when the producer does not declare it.
    fn layout<E: WorthEntity>(&self) -> Result<&'p EntityLayout, Unproduced> {
        self.layouts.get(&E::ENTITY.table()).ok_or_else(|| {
            Unproduced::refused(format!(
                "producer `{}` read `{}`, which its `reads` does not declare",
                self.producer,
                E::NAME
            ))
        })
    }

    /// Whether row `id` exists on the branch.
    pub fn exists<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<bool, Unproduced> {
        self.layout::<E>()?;
        self.reads.exists(id.id())
    }

    /// Row `id`, or `None` when it does not exist. Its row aspect and every
    /// counter and secret aspect are tracked reads.
    pub fn get<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<Option<E>, Unproduced> {
        let layout = self.layout::<E>()?;
        let Some(row) = self.reads.get(id.id(), layout.row)? else {
            return Ok(None);
        };
        let mut sides: BTreeMap<SchemaAspectId, Option<Value>> = BTreeMap::new();
        for (_, aspect) in &layout.sides {
            let cell = self.reads.get(id.id(), *aspect)?;
            sides.insert(*aspect, cell.and_then(|cell| cell.first().cloned()));
        }
        let slots = layout
            .slots(&row, |aspect| Ok(sides.get(&aspect).cloned().flatten()))
            .map_err(|error| Unproduced::refused(error.to_string()))?;
        E::from_slots(&slots)
            .map(Some)
            .map_err(|error| Unproduced::refused(error.to_string()))
    }
}
