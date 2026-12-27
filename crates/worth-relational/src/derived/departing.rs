//! Terminal transitions consume only the replacing writer's parent image.
//! Ownership is local to a subject. A lineage link additionally needs the
//! owner's gate, including for a parent whose row has already retired.
use crate::naming::{
    gate_key, held_by, lineage_record, EntityLineage, LineageSource, NameHolder, PersistentName,
    Record,
};
use crate::rows::{aspect_key, locate, out_key, ownership, Draft, OwnershipRow};
use crate::schema::{DerivedReads, Terminal, Unproduced};
use crate::Error;
use std::sync::Arc;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::{InlineBytes, PersistentNameId, Value};

/// A disclosed prior slot with cells in the requested aspect order.
// v2-guard: plain-data
pub struct DepartingRow {
    pub key: InlineBytes,
    pub entity: EntityId,
    pub fields: Vec<Arc<[Value]>>,
    pub lineage: Option<EntityLineage<EntityId>>,
}

struct Previous<'a> {
    rows: &'a mut Draft,
    writer: Terminal,
}

impl LineageSource for Previous<'_> {
    type Fault = Error;

    fn record(&mut self, name: PersistentNameId) -> Result<Option<Record>, Error> {
        if !self.rows.contains(&gate_key(self.writer.owner, name))? {
            return Ok(None);
        }
        lineage_record(self.rows, name)
    }

    fn visible(&mut self, record: &Record) -> Result<bool, Error> {
        Ok(record.owner == Some(self.writer.owner) && record.scopes == [self.writer.scope])
    }
}

impl Previous<'_> {
    fn departing(
        &mut self,
        table: TableId,
        fields: &[SchemaAspectId],
    ) -> Result<Vec<DepartingRow>, Error> {
        let range = ownership(self.writer.subject, self.writer.output).items_range();
        let mut slots = Vec::new();
        self.rows.scan_while(&range, false, |at, cell| {
            if at.item().table() == table {
                slots.push((OwnershipRow::decode(cell)?.key, at.item()));
            }
            Ok(true)
        })?;
        slots.sort_unstable();
        let mut prior = Vec::with_capacity(slots.len());
        for (key, entity) in slots {
            let at = locate(self.rows, entity)?.ok_or(Error::Corrupt("missing emitted row"))?;
            if at.scope != self.writer.scope
                || !self
                    .rows
                    .contains(&out_key(entity, self.writer.via, self.writer.owner))?
            {
                continue;
            }
            let lineage = match held_by(self.rows, NameHolder::Entity(entity))? {
                Some(name) => EntityLineage::visible(self, entity, PersistentName::minted(name))?,
                None => None,
            };
            let mut cells = Vec::with_capacity(fields.len());
            for &field in fields {
                cells.push(
                    self.rows
                        .values(&aspect_key(at, entity, field))?
                        .unwrap_or_default(),
                );
            }
            prior.push(DepartingRow {
                key,
                entity,
                fields: cells,
                lineage,
            });
        }
        Ok(prior)
    }
}

impl DerivedReads<'_, '_> {
    /// The terminal subject's committed rows in exact key order. Only
    /// writer fields can be requested, never derived outputs.
    pub fn departing(
        &mut self,
        table: TableId,
        fields: &[SchemaAspectId],
    ) -> Result<Vec<DepartingRow>, Unproduced> {
        self.with_parent(table, fields, |rows, writer| {
            Previous { rows, writer }.departing(table, fields)
        })
    }
}
