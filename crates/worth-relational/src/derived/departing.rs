//! Terminal transitions consume only the replacing writer's parent image.
//! A landing's image also has the rows only the source holds.
//! Ownership is local to a subject. A lineage link additionally needs the
//! owner's gate, including for a parent whose row has already retired.
use crate::naming::{
    gate_key, held_by, lineage_record, EntityLineage, LineageSource, NameHolder, PersistentName,
    Record,
};
use crate::rows::{aspect_key, locate, out_key, ownership, Draft, OwnershipRow};
use crate::schema::{DerivedReads, Holder, Incoming, ProducerStop, Standing, Terminal};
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
    fn slots(&mut self, table: TableId) -> Result<Vec<(InlineBytes, EntityId)>, Error> {
        let range = ownership(self.writer.subject, self.writer.output).items_range();
        let mut slots = Vec::new();
        self.rows.scan_while(&range, false, |at, cell| {
            if at.item().table() == table {
                slots.push((OwnershipRow::decode(cell)?.key, at.item()));
            }
            Ok(true)
        })?;
        Ok(slots)
    }

    fn departing(
        &mut self,
        slots: Vec<(InlineBytes, EntityId)>,
        fields: &[SchemaAspectId],
    ) -> Result<Vec<DepartingRow>, Error> {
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

/// The rows a landing leaves standing, each read from the side that has it.
fn standing(
    rows: &mut Draft,
    writer: Terminal,
    (incoming, set): (&Incoming, &Standing),
    (table, fields): (TableId, &[SchemaAspectId]),
) -> Result<Vec<DepartingRow>, Error> {
    let (mut here, mut there) = (Vec::new(), Vec::new());
    for ((_, key), holder) in set.slots.iter().filter(|((t, _), _)| *t == table.get()) {
        match *holder {
            Holder::Target(id) => here.push((key.clone(), id)),
            Holder::Source { id, .. } => there.push((key.clone(), id)),
        }
    }
    let mut source = Draft::new(incoming.source.clone());
    let origin = Terminal {
        owner: set.owner,
        ..writer
    };
    let mut prior = Previous { rows, writer }.departing(here, fields)?;
    let rows = &mut source;
    let local = |id| incoming.ids.get(&id).copied().unwrap_or(id);
    for mut row in (Previous {
        rows,
        writer: origin,
    })
    .departing(there, fields)?
    {
        row.entity = local(row.entity);
        if let Some(lineage) = &mut row.lineage {
            lineage.entity = row.entity;
        }
        for cell in &mut row.fields {
            if cell.iter().any(|value| matches!(value, Value::Entity(_))) {
                let mapped = cell.iter().map(|value| {
                    if let Value::Entity(id) = value {
                        return Value::Entity(local(*id));
                    }
                    value.clone()
                });
                *cell = mapped.collect();
            }
        }
        prior.push(row);
    }
    Ok(prior)
}

impl DerivedReads<'_, '_> {
    /// The terminal subject's prior rows in exact key order. Only
    /// writer fields can be requested, never derived outputs.
    pub fn departing(
        &mut self,
        table: TableId,
        fields: &[SchemaAspectId],
    ) -> Result<Vec<DepartingRow>, ProducerStop> {
        self.with_parent(table, fields, |rows, writer, incoming| {
            let mut prior = match incoming {
                Some(incoming) => standing(rows, writer, incoming, (table, fields))?,
                None => {
                    let mut head = Previous { rows, writer };
                    let slots = head.slots(table)?;
                    head.departing(slots, fields)?
                }
            };
            prior.sort_unstable_by(|a, b| a.key.cmp(&b.key));
            Ok(prior)
        })
    }
}
