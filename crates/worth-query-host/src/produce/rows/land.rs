//! How a set reaches the spine: the blob content a producer attaches to
//! its rows, then each finished row image.

use worth_query_decl::{WorthEntity, WorthProducer};
use worth_relational::Unproduced;
use worth_value::{InlineBytes, WorthBinaryValue};

use super::{Image, RowSet, Slot};
use crate::produce::{refusal, ProducerReads};

impl<W: WorthProducer> RowSet<W> {
    /// Attaches `content`, in its canonical column encoding, to field
    /// `index` of the row `row` names: once, and only to a row of this set.
    /// The field must be a stored blob field of the row's entity, which
    /// the caller's `FieldRef` proves and the landing checks again.
    pub(super) fn attach<E: WorthEntity, T: WorthBinaryValue>(
        &mut self,
        row: &Slot<E>,
        index: usize,
        content: &T,
    ) -> Result<(), Unproduced> {
        if self.failed {
            return Err(Unproduced::refused("a previous emission failed"));
        }
        self.failed = true;
        if !self.owns(row) {
            return Err(Unproduced::refused("a blob attached to a foreign slot"));
        }
        let bytes = worth_value::encode_column(content).map_err(refusal)?;
        let bytes = InlineBytes::try_new(bytes.into_vec()).map_err(refusal)?;
        let image = self
            .rows
            .get_mut(&(E::ENTITY.table(), row.key.clone()))
            .ok_or_else(|| Unproduced::refused("a blob attached to an unknown slot"))?;
        if image.attached.insert(index, bytes).is_some() {
            return Err(Unproduced::refused("a blob attached twice to one field"));
        }
        self.failed = false;
        Ok(())
    }

    pub(in crate::produce) fn finish(
        self,
        reads: &mut ProducerReads<'_, '_, '_>,
    ) -> Result<(), Unproduced> {
        if self.failed {
            return Err(Unproduced::refused("invalid emitted row set"));
        }
        for ((table, key), image) in self.rows {
            let Image {
                entity,
                slots,
                attached,
            } = image;
            let layout = reads
                .inputs
                .emitted
                .get(&table)
                .ok_or_else(|| Unproduced::refused("unknown emitted table"))?;
            if slots.len() != layout.slots.len()
                || reads.inputs.declared.get(&table) != Some(entity)
            {
                return Err(Unproduced::refused("wrong emitted row layout"));
            }
            let mut fields = Vec::new();
            let mut blobs = Vec::new();
            let cells = layout.slots.iter().zip(layout.fields).zip(slots);
            for (index, ((slot, field), value)) in cells.enumerate() {
                if let Some(content) = attached.get(&index) {
                    if field.derivation().is_some() {
                        return Err(Unproduced::refused("a blob attached to a derived field"));
                    }
                    blobs.push((slot.aspect, content.clone()));
                } else if field.derivation().is_none() {
                    let cell = value
                        .as_ref()
                        .map(|v| slot.cell(v))
                        .transpose()
                        .map_err(refusal)?
                        .unwrap_or_default();
                    fields.push((slot.aspect, cell));
                }
            }
            if blobs.len() != attached.len() {
                return Err(Unproduced::refused("a blob attached to no emitted field"));
            }
            reads.reads.emit(table, key.clone(), fields)?;
            for (aspect, content) in blobs {
                reads.reads.emit_blob(table, key.clone(), aspect, content)?;
            }
        }
        for (link, from, to) in self.links {
            if !reads.inputs.relations.contains(&link) {
                return Err(Unproduced::refused("unknown emitted relation"));
            }
            reads.reads.emit_link(link.kind().get(), from, to)?;
        }
        for ((_, key), (scheme, apply)) in self.names {
            if scheme.is_some_and(|s| !reads.inputs.naming.contains(&s)) {
                return Err(Unproduced::refused("unknown naming scheme"));
            }
            apply(reads.reads, key)?;
        }
        Ok(())
    }
}
