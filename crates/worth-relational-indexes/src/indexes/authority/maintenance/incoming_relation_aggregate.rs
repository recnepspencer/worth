//! Incremental reduction of the affected sources' predecessor and successor rows.
use super::{
    persistent_allocation::{MapAllocation, row_copy_bounds},
    root_view::IndexRootView,
    work::MaintenanceWork,
};
use crate::contracts::identity::data::{EntityId, KindId};
use crate::contracts::indexes::data::{
    definition::DerivedIndexKind,
    entry_map::{DerivedIndexEntryMap, DerivedIndexEntryMapOwnerPort as _, DerivedIndexRows, DerivedIndexRowsOwnerPort as _},
    incoming_relation_aggregate::{IncomingRelationAggregateOp as Op, IncomingRelationAggregateState as State},
    maintenance::DerivedIndexMaintenanceDenialKind as Denial,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::query_locus_projection::authoritative_state_query_locus_value;

mod deltas;
mod invariant_read;
mod preview_delta;
pub(in super::super) mod reconstruction;
pub(super) use deltas::{rebuild, refresh};

type Entries = DerivedIndexEntryMap<EntityId, State>;

#[derive(Clone, Copy)]
pub(super) struct Contract<'a> {
    relation_kind: KindId,
    target_kind: KindId,
    source_field: &'a AspectFieldLocator,
    op: Op,
}

impl<'a> Contract<'a> {
    pub(super) fn from_kind(kind: &'a DerivedIndexKind) -> Option<Self> {
        let DerivedIndexKind::IncomingRelationFieldAggregate {
            relation_kind,
            target_kind,
            source_field,
            op,
        } = kind
        else {
            return None;
        };
        Some(Self {
            relation_kind: *relation_kind,
            target_kind: *target_kind,
            source_field,
            op: *op,
        })
    }
}

pub(super) fn empty(
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<
    crate::branch::indexes::data::incoming_relation_aggregate::IncomingRelationAggregateIndex,
    Denial,
> {
    use super::cold_projection::funding::tree_bytes;
    use crate::contracts::identity::data::RelationId;
    super::persistent_allocation::prepare_empty_map::<EntityId, State>(work)?;
    let outgoing = tree_bytes::<(EntityId, im::OrdMap<EntityId, im::OrdSet<RelationId>>)>(0)?
        + tree_bytes::<(RelationId, (EntityId, EntityId))>(0)?;
    work.prepare(2, outgoing)?;
    Ok(Default::default())
}

fn source_value(
    execution: &ExecutionRequest<'_, '_>,
    view: &IndexRootView,
    source: EntityId,
    kind: KindId,
    field: &AspectFieldLocator,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<State, Denial> {
    let invalid = State {
        invalid: 1,
        ..State::default()
    };
    let plans = view.schema_authority().aspect_plans();
    work.lookup(plans.entity_plans.len(), 1)?;
    let Some(plan) = plans.entity_plans.get(&kind) else {
        return Ok(invalid);
    };
    super::field_keys::prepare_scope(plan, field, work)?;
    if crate::indexes::projected_field_values::entity_index_projection_scope(plan, field).is_none()
    {
        return Ok(invalid);
    }
    let head = view.head(execution, source.partition_id, work)?;
    let record = head
        .as_ref()
        .and_then(|head| head.entity_arena().get_slot(source.slot_index()));
    let value = record.as_ref().and_then(|record| {
        authoritative_state_query_locus_value(record.extra().authoritative_aspect_state(), field)
    });
    Ok(signed_contribution(value))
}

fn signed_contribution(value: Option<&AspectValue>) -> State {
    match value {
        Some(AspectValue::Int64(value)) => State {
            sum: i128::from(*value),
            sources: 1,
            ..State::default()
        },
        _ => State {
            invalid: 1,
            ..State::default()
        },
    }
}

fn edit(
    entries: &mut Entries,
    target: EntityId,
    contribution: State,
    add: bool,
    allocation: &mut MapAllocation,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<(), Denial> {
    work.lookup(entries.len(), 1)?;
    let previous = entries
        .get(&target)
        .and_then(|rows| rows.get(0))
        .copied()
        .unwrap_or_default();
    let next = combine(previous, contribution, add).ok_or(Denial::PriorEntryMismatch)?;
    allocation.prepare::<EntityId, State>(entries.len(), 1, work)?;
    let mut rows = DerivedIndexRows::default();
    if next != State::default() {
        work.derive_row()?;
        allocation.prepare_key::<EntityId>(work)?;
        let (path, _) = row_copy_bounds::<State>(1, rows.is_inline())?;
        work.prepare(
            1,
            (path
                + worth_foundational::allocation_layout::arc_bytes::<State>()
                    .expect("sized Arc layout")) as u64,
        )?;
        rows.insert(0, next);
    }
    entries.replace(target, rows);
    work.note_entry_edits(1);
    Ok(())
}

fn combine(left: State, right: State, add: bool) -> Option<State> {
    let count = |left: u64, right| {
        if add {
            left.checked_add(right)
        } else {
            left.checked_sub(right)
        }
    };
    Some(State {
        sum: if add {
            left.sum.checked_add(right.sum)?
        } else {
            left.sum.checked_sub(right.sum)?
        },
        sources: count(left.sources, right.sources)?,
        ambiguous: count(left.ambiguous, right.ambiguous)?,
        invalid: count(left.invalid, right.invalid)?,
    })
}
