//! Installation and witnessed row emission shared by paths and pairs.
use super::{
    aspect_id, refusal, AspectDecl, DerivedDecl, EntityId, EntityLayout, InlineBytes, Install,
    LinkedInput, ProducedOutput, ProducerRegistry, SchemaAspectId, TableId, Unproduced, Value,
};
use crate::schema::{UndecidedReason, WorkMeter};
use std::{collections::BTreeSet, sync::Arc};
use worth_relational::DerivedReads;

impl ProducerRegistry {
    pub(super) fn install_settled(&mut self, name: &'static str, install: Install) {
        if self.settled.insert(name, install).is_some() {
            self.twice.get_or_insert(name);
        }
    }
}

pub(super) fn output(
    producer: &'static str,
    table: TableId,
    aspect: SchemaAspectId,
    meter: Arc<WorkMeter>,
    links: Vec<(worth_query_decl::LinkedInput, LinkedInput)>,
    mut derived: DerivedDecl,
) -> ProducedOutput {
    for (_, link) in links {
        derived = derived.linked_input(link);
    }
    ProducedOutput {
        meter: Some(meter),
        producer,
        table,
        aspect: AspectDecl::field(aspect, table, worth_authz::FieldPolicy::Open),
        derived,
    }
}

pub(super) fn emit_settled(
    reads: &mut DerivedReads<'_, '_>,
    (name, layout): (&'static str, &EntityLayout),
    key: InlineBytes,
    ends: impl IntoIterator<Item = (usize, Value)>,
    answer: Result<Vec<Option<Value>>, UndecidedReason>,
    witnesses: BTreeSet<EntityId>,
) -> Result<(), Unproduced> {
    let mut fields = Vec::new();
    let undecided = answer.is_err();
    let mut slots = answer.unwrap_or_else(|reason| {
        fields.push((
            aspect_id(name, "status", 0),
            vec![Value::Bytes(key.clone()), Value::text(reason.stored())],
        ));
        vec![None; layout.slots.len()]
    });
    for (side, (at, end)) in ends.into_iter().enumerate() {
        if undecided {
            fields.push((aspect_id(name, "gap", side), vec![end.clone()]));
        }
        if let Some(slot) = slots.get_mut(at) {
            *slot = Some(end);
        }
    }
    for (slot, value) in layout.slots.iter().zip(slots) {
        if let Some(value) = value {
            fields.push((slot.aspect, slot.cell(&value).map_err(refusal)?));
        }
    }
    reads.emit_witnessed(layout.table, key, fields, witnesses)
}
