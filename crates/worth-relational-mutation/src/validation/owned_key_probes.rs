//! Owner-scoped child keys claimed by the exact applied child and edge delta.
use std::collections::{BTreeMap, BTreeSet};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest, MapKernelStop, WorkCeilingDenial};
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational_branch::internal_port::branch::structural_state::StructuralStateView;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::query_locus_projection::authoritative_state_query_locus_value;
use worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState;
use worth_relational_storage::internal_port::storage::partition::AdjacencyDirection;

use super::unique_field_probes::{charge, map_search_work};
use crate::contracts::identity::data::{EntityId, KindId};
use crate::contracts::indexes::data::definition::DerivedIndexId;
use crate::contracts::indexes::data::owned_key::OwnedKeyScope;
use crate::contracts::storage::data::authoritative_field_comparison_key::AuthoritativeFieldComparisonKey as Key;
use crate::contracts::transactions::data::outcomes::{
    commit_conflict::{CommitConflict, CommitConflictOwnerPort as _},
    conflict_class::ConflictClass,
    transaction_commit_error::TransactionCommitError,
};
use crate::contracts::transactions::data::primitives::RecordRef;

/// Two live children would hold `key` under `owner`.
pub fn collision(scope: OwnedKeyScope<'_>, owner: EntityId, key: AspectValue) -> CommitConflict {
    CommitConflict::new(ConflictClass::OwnedKeyCollision {
        relation_kind_id: scope.relation_kind_id,
        owner,
        key,
    })
}

#[derive(Debug)]
pub struct OwnedKeyProbeClaims {
    index_id: DerivedIndexId,
    relation_kind_id: KindId,
    child_kind_id: KindId,
    key_locator: AspectFieldLocator,
    keys: BTreeMap<(EntityId, Key), OwnedKeyChange>,
    _memory: Option<ExecutionMemoryReservation>,
}

#[derive(Debug, Default)]
struct OwnedKeyChange {
    writer: Option<(EntityId, AspectValue)>,
    retiring: BTreeSet<EntityId>,
}

/// One candidate key and the predecessors this candidate removes from it.
pub struct OwnedKeyClaim<'a> {
    pub owner: EntityId,
    pub writer: EntityId,
    pub value: &'a AspectValue,
    pub retiring: &'a BTreeSet<EntityId>,
}

impl OwnedKeyProbeClaims {
    pub fn scope(&self) -> OwnedKeyScope<'_> {
        OwnedKeyScope {
            index_id: self.index_id,
            relation_kind_id: self.relation_kind_id,
            child_kind_id: self.child_kind_id,
            key_locator: &self.key_locator,
        }
    }

    pub fn claims(&self) -> impl Iterator<Item = OwnedKeyClaim<'_>> {
        self.keys.iter().filter_map(|((owner, _), change)| {
            let (writer, value) = change.writer.as_ref()?;
            Some(OwnedKeyClaim {
                owner: *owner,
                writer: *writer,
                value,
                retiring: &change.retiring,
            })
        })
    }
}

type Rows<'a> = Vec<(EntityId, &'a AspectValue)>;

/// O(J log J) over the applied entity and relation slot journal: a child is
/// affected by its own key write or by an edge to or from its owner.
pub fn collect(
    execution: &ExecutionRequest<'_, '_>,
    scope: OwnedKeyScope<'_>,
    before: &StructuralStateView<'_>,
    after: &StructuralStateView<'_>,
    working: &WorkingState,
    rejudged: &[RecordRef],
) -> Result<Option<OwnedKeyProbeClaims>, TransactionCommitError> {
    let children = affected_children(execution, scope, before, after, working, rejudged)?;
    if children.is_empty() {
        return Ok(None);
    }
    let mut bytes = scope.key_locator.owned_retained_bytes() as u64;
    for child in children.keys() {
        for view in [before, after] {
            if let Some(value) = child_key(view, scope, *child) {
                bytes = bytes.saturating_add(encoded_bytes(value)?.saturating_mul(3) + 512);
            }
        }
    }
    let memory = execution.reserve_retained_memory(bytes)?;
    let mut keys = BTreeMap::<(EntityId, Key), OwnedKeyChange>::new();
    for (child, must_judge) in children {
        let old = owned_rows(execution, scope, before, child)?;
        let new = owned_rows(execution, scope, after, child)?;
        if old == new && !must_judge {
            continue;
        }
        for (owner, value) in old {
            let change = change_for(execution, &mut keys, owner, value)?;
            charge(execution, map_search_work(change.retiring.len()))?;
            change.retiring.insert(child);
        }
        for (owner, value) in new {
            let change = change_for(execution, &mut keys, owner, value)?;
            if change
                .writer
                .as_ref()
                .is_some_and(|(held, _)| *held != child)
            {
                return Err(collision(scope, owner, value.clone()).into());
            }
            change.writer = Some((child, value.clone()));
        }
    }
    keys.retain(|_, change| change.writer.is_some());
    Ok((!keys.is_empty()).then(|| OwnedKeyProbeClaims {
        index_id: scope.index_id,
        relation_kind_id: scope.relation_kind_id,
        child_kind_id: scope.child_kind_id,
        key_locator: scope.key_locator.clone(),
        keys,
        _memory: memory,
    }))
}

fn affected_children(
    execution: &ExecutionRequest<'_, '_>,
    scope: OwnedKeyScope<'_>,
    before: &StructuralStateView<'_>,
    after: &StructuralStateView<'_>,
    working: &WorkingState,
    rejudged: &[RecordRef],
) -> Result<BTreeMap<EntityId, bool>, WorkCeilingDenial> {
    let mut children = BTreeMap::new();
    let mut add = |child: EntityId, must_judge: bool| -> Result<(), WorkCeilingDenial> {
        charge(execution, map_search_work(children.len()))?;
        *children.entry(child).or_insert(false) |= must_judge;
        Ok(())
    };
    for (partition, journal) in working.mutation_journal() {
        for view in [before, after] {
            for slot in &journal.entity_slots {
                charge(execution, 1)?;
                if let Some(entity) = view.entity_metadata_for_slot(*partition, *slot)
                    && entity.kind_id == scope.child_kind_id
                {
                    add(entity.entity_id, false)?;
                }
            }
            for slot in &journal.relation_slots {
                charge(execution, 1)?;
                if let Some(edge) = view.relation_metadata_for_slot(*partition, *slot)
                    && edge.kind_id == scope.relation_kind_id
                {
                    add(edge.source, false)?;
                }
            }
        }
    }
    for record in rejudged {
        charge(execution, 1)?;
        let child = match record {
            RecordRef::Entity(entity) => after
                .entity_metadata(*entity)
                .filter(|entity| entity.kind_id == scope.child_kind_id)
                .map(|entity| entity.entity_id),
            RecordRef::Relation(relation) => after
                .relation_metadata(*relation)
                .filter(|edge| edge.kind_id == scope.relation_kind_id)
                .map(|edge| edge.source),
        };
        if let Some(child) = child {
            add(child, true)?;
        }
    }
    Ok(children)
}

/// The child's live `(owner, key)` rows. Cardinality admits at most one owner;
/// an overfull draft is still judged here so no edge escapes the key law.
fn owned_rows<'a>(
    execution: &ExecutionRequest<'_, '_>,
    scope: OwnedKeyScope<'_>,
    view: &StructuralStateView<'a>,
    child: EntityId,
) -> Result<Rows<'a>, WorkCeilingDenial> {
    let Some(value) = child_key(view, scope, child) else {
        return Ok(Vec::new());
    };
    let relations = view.try_kind_relation_candidates(
        child,
        scope.relation_kind_id,
        AdjacencyDirection::Outgoing,
        |work, _| charge(execution, work),
    )?;
    Ok(relations
        .into_iter()
        .filter_map(|relation| view.relation_metadata(relation))
        .filter(|edge| edge.kind_id == scope.relation_kind_id && edge.source == child)
        .map(|edge| (edge.target, value))
        .collect())
}

fn child_key<'a>(
    view: &StructuralStateView<'a>,
    scope: OwnedKeyScope<'_>,
    child: EntityId,
) -> Option<&'a AspectValue> {
    let metadata = view.entity_metadata(child)?;
    if metadata.kind_id != scope.child_kind_id {
        return None;
    }
    authoritative_state_query_locus_value(view.entity_aspect_state(child), scope.key_locator)
}

fn change_for<'m>(
    execution: &ExecutionRequest<'_, '_>,
    keys: &'m mut BTreeMap<(EntityId, Key), OwnedKeyChange>,
    owner: EntityId,
    value: &AspectValue,
) -> Result<&'m mut OwnedKeyChange, WorkCeilingDenial> {
    let width = encoded_bytes(value)?;
    charge(
        execution,
        map_search_work(keys.len()).saturating_mul(width.saturating_add(1)),
    )?;
    Ok(keys
        .entry((owner, Key::from_aspect_value(value)))
        .or_default())
}

fn encoded_bytes(value: &AspectValue) -> Result<u64, WorkCeilingDenial> {
    Key::required_encoded_capacity_bytes(value).ok_or(WorkCeilingDenial::Stopped(
        MapKernelStop::WorkCounterOverflow,
    ))
}
