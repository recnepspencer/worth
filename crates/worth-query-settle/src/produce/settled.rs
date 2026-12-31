//! Installation and witnessed row emission shared by paths and pairs.
use super::{
    codec, fetch, AspectDecl, DerivedDecl, EntityId, EntityLayout, Install, ProducedOutput,
    ProducerLabel, RawBytes, SettlementBindings, TableId, Value,
};
use crate::schema::{UndecidedReason, WorkMeter};
use std::{collections::BTreeSet, sync::Arc};
use worth_relational::{DerivedReads, ProducerStop};

impl SettlementBindings {
    pub(super) fn install_settled(&mut self, name: &'static str, install: Install) {
        if self.settled.insert(name, install).is_some() {
            self.twice.get_or_insert(name);
        }
    }
}

pub(super) fn output(
    producer: &'static str,
    table: TableId,
    meter: Arc<WorkMeter>,
    links: Vec<fetch::Link>,
    mut derived: DerivedDecl,
) -> ProducedOutput {
    for (_, link) in links {
        derived = derived.linked_input(link);
    }
    ProducedOutput {
        group: None,
        meter: Some(meter),
        producer,
        table,
        aspect: AspectDecl::field(derived.output(), table, worth_authz::FieldPolicy::Open),
        derived: derived.labelled(ProducerLabel {
            producer,
            field: None,
        }),
    }
}

pub(super) fn emit_settled(
    reads: &mut DerivedReads<'_, '_>,
    (name, layout): (&'static str, &EntityLayout),
    key: RawBytes,
    ends: impl IntoIterator<Item = (usize, Value)>,
    answer: Result<Vec<Option<Value>>, UndecidedReason>,
    witnesses: BTreeSet<EntityId>,
) -> Result<(), ProducerStop> {
    let mut fields = Vec::new();
    let undecided = answer.is_err();
    let mut slots = match answer {
        Ok(slots) => slots,
        Err(reason) => {
            let status = [key.clone(), fetch::bytes(&reason)?].map(Value::Bytes);
            fields.push((crate::schema::status_id(name), status.to_vec()));
            vec![None; layout.field_slots().len()]
        }
    };
    for (side, (at, end)) in ends.into_iter().enumerate() {
        if undecided {
            fields.push((crate::schema::gap_id(name, side), vec![end.clone()]));
        }
        if let Some(slot) = slots.get_mut(at) {
            *slot = Some(end);
        }
    }
    for (slot, value) in layout.field_slots().zip(slots) {
        if let Some(value) = value {
            fields.push((slot.aspect(), slot.cell(&value).map_err(codec)?));
        }
    }
    reads.emit_witnessed(layout.table(), key, fields, witnesses)
}
