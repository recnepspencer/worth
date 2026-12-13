//! Typed complete sets, local to one callback invocation.

use std::collections::BTreeMap;
use std::marker::PhantomData;

use worth_id::TableId;
use worth_query_decl::{Emits, WorthEntity, WorthProducer};
use worth_relational::Unproduced;
use worth_value::{InlineBytes, Value};

use super::{refusal, ProducerReads};

/// A local row handle. The permanent entity id is assigned at settlement.
pub struct Slot<E: WorthEntity> {
    key: InlineBytes,
    entity: PhantomData<fn() -> E>,
}

impl<E: WorthEntity> Slot<E> {
    /// The exact local key supplied to the writer.
    pub fn key(&self) -> &[u8] {
        self.key.as_bytes()
    }
}

/// A producer supplies the entire set each time. Omissions retract rows.
// v2-guard: law-trait
pub trait Emit<W: WorthProducer> {
    fn put<E: WorthEntity>(&mut self, key: &[u8], row: E) -> Result<Slot<E>, Unproduced>
    where
        W: Emits<E>;
}

/// The current subject's rows, ordered by table and exact key.
pub struct RowSet<W: WorthProducer> {
    rows: BTreeMap<(TableId, InlineBytes), Vec<Option<Value>>>,
    failed: bool,
    writer: PhantomData<fn() -> W>,
}

impl<W: WorthProducer> Emit<W> for RowSet<W> {
    fn put<E: WorthEntity>(&mut self, key: &[u8], row: E) -> Result<Slot<E>, Unproduced>
    where
        W: Emits<E>,
    {
        if self.failed {
            return Err(Unproduced::refused("a previous emission failed"));
        }
        self.failed = true;
        if !W::PRODUCER.emitted().any(|decl| decl == &E::ENTITY) {
            return Err(Unproduced::refused("undeclared emitted table"));
        }
        let key = InlineBytes::try_new(key).map_err(refusal)?;
        let entry = self.rows.entry((E::ENTITY.table(), key.clone()));
        let std::collections::btree_map::Entry::Vacant(entry) = entry else {
            return Err(Unproduced::refused("duplicate emitted row key"));
        };
        entry.insert(row.into_slots().map_err(refusal)?);
        self.failed = false;
        Ok(Slot {
            key,
            entity: PhantomData,
        })
    }
}

impl<W: WorthProducer> RowSet<W> {
    pub(super) fn new() -> Self {
        Self {
            rows: BTreeMap::new(),
            failed: false,
            writer: PhantomData,
        }
    }

    pub(super) fn finish(self, reads: &mut ProducerReads<'_, '_, '_>) -> Result<(), Unproduced> {
        if self.failed {
            return Err(Unproduced::refused("invalid emitted row set"));
        }
        for ((table, key), slots) in self.rows {
            let layout = reads
                .inputs
                .emitted
                .get(&table)
                .ok_or_else(|| Unproduced::refused("unknown emitted table"))?;
            if slots.len() != layout.slots.len() {
                return Err(Unproduced::refused("wrong emitted row width"));
            }
            let mut fields = Vec::new();
            for ((slot, field), value) in layout.slots.iter().zip(layout.fields).zip(slots) {
                if field.derivation().is_none() {
                    let cell = value
                        .as_ref()
                        .map(|v| slot.cell(v))
                        .transpose()
                        .map_err(refusal)?
                        .unwrap_or_default();
                    fields.push((slot.aspect, cell));
                }
            }
            reads.reads.emit(table, key, fields)?;
        }
        Ok(())
    }
}
