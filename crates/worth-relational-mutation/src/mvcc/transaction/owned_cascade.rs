//! Expand staged owner deletions into the exact owned-child closure.
//!
//! The closure becomes ordinary staged deletions before plan normalization, so
//! footprint, lineage, integrity, publication and replay judge one explicit
//! plan. A refusal leaves the transaction's authored intents unchanged.
use std::collections::BTreeSet;
use worth_execution::{
    ExecutionMemoryReservation, ExecutionOrderedMap, ExecutionOrderedMapDenial, ExecutionRequest,
};
use worth_foundational::allocation_layout::{copied_str_bytes, vec_bytes};
use worth_relational_branch::internal_port::branch::structural_state::{
    StructuralStateView, VisibleRelationMetadata,
};
use worth_relational_branch::internal_port::branch::root::schema::RelationalBranchRootSchemaAuthority;
use crate::contracts::identity::data::{EntityId, KindId, RelationId};
use crate::contracts::schema::data::relation_integrity::declarations::EndpointDeletionIntegrityMode as Mode;
use crate::contracts::schema::data::{
    RelationKindRegistration, RelationalSchemaRegistry, RelationalSchemaRegistryFieldsPort as _,
};
use crate::contracts::transactions::data::intents::mutation_intent::{
    DeleteEntityIntent, DeleteRelationIntent, EntityMutationIntent, MutationIntent,
    RelationMutationIntent,
};
use crate::contracts::transactions::data::outcomes::{
    commit_conflict::{CommitConflict, CommitConflictOwnerPort as _},
    conflict_class::ConflictClass,
    transaction_commit_error::TransactionCommitError,
};
use crate::contracts::transactions::data::primitives::WorkerIntentBatch;
use crate::validation::unique_field_probes::charge;

use super::normalized_plan::{copy_overflow, request_denial, reserve_copy};

mod contract_fold;

const CASCADE_WORKER: &str = "relational-owned-cascade";

/// The deletions that complete `staged` under its cascading owner relations,
/// in canonical record order. `None` when no staged deletion owns children.
/// A transfer with an explicit body refuses any incumbent edge that would
/// otherwise add an effect outside that body.
///
/// Work is the closure's live incidence, charged to the original request
/// before each edge is read.
pub fn expand(
    execution: &ExecutionRequest<'_, '_>,
    schema: &RelationalBranchRootSchemaAuthority,
    view: &StructuralStateView<'_>,
    staged: &[WorkerIntentBatch],
    require_explicit: bool,
) -> Result<Option<FundedCascadeBatch>, TransactionCommitError> {
    let Some(schema) = schema.owned_cascade_registry() else {
        return Ok(None);
    };
    let staged = StagedRemovals::of(execution, staged)?;
    if staged.entities.is_empty() {
        return Ok(None);
    }
    let closure = OwnedClosure::discover(execution, schema, view, &staged, require_explicit)?;
    if closure.children.is_empty() {
        return Ok(None);
    }
    let internal = closure.internal_relations(execution, schema, view, &staged)?;
    closure.into_batch(execution, internal, &staged).map(Some)
}

fn declares_cascade(schema: &RelationalSchemaRegistry) -> bool {
    schema.owner_relation_kinds().values().any(cascades)
}

/// The contract group determines whether an incumbent edge can cause an
/// implicit child deletion. An explicitly released edge does not participate.
#[derive(Default)]
struct EndpointDeletionContracts {
    cascades: bool,
    rejects_live_incidence: bool,
    requires_same_commit_removal: bool,
}

impl EndpointDeletionContracts {
    fn of(registration: &RelationKindRegistration) -> Self {
        let mut result = Self::default();
        for contract in &registration
            .relation_integrity
            .endpoint_deletion_integrity_contracts
        {
            let (cascade, veto) = match contract.mode {
                Mode::CascadeDeleteEntities => (true, false),
                Mode::RejectDeleteWithLiveRelations => (false, true),
                Mode::RequireRelationDeletionInSameCommit => {
                    result.requires_same_commit_removal = true;
                    (false, false)
                }
                Mode::RequireRelationRetirement => (false, false),
                _ => (false, true),
            };
            (result.cascades, result.rejects_live_incidence) = contract_fold::record(
                result.cascades,
                result.rejects_live_incidence,
                cascade,
                veto,
            );
        }
        result
    }

    fn needs_internal_removal(&self) -> bool {
        self.cascades || self.requires_same_commit_removal
    }
}

fn cascades(registration: &RelationKindRegistration) -> bool {
    EndpointDeletionContracts::of(registration).cascades
}

type CascadeSet<T> = ExecutionOrderedMap<T, ()>;

/// Holds backing authority until the transaction accepts the expanded batch.
pub struct FundedCascadeBatch {
    pub batch: WorkerIntentBatch,
    pub memory: Option<ExecutionMemoryReservation>,
}

fn insert<T: Ord + Copy>(
    set: &mut CascadeSet<T>,
    value: T,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<bool, TransactionCommitError> {
    if set.contains_key(&value) {
        return Ok(false);
    }
    set.insert_cloned_native_for_request(&value, &(), *execution)
        .map_err(ordered_denial)?;
    Ok(true)
}

fn ordered_denial(cause: ExecutionOrderedMapDenial) -> TransactionCommitError {
    match cause {
        ExecutionOrderedMapDenial::Request(stop) => request_denial(stop),
        ExecutionOrderedMapDenial::CapacityOverflow => copy_overflow(),
        ExecutionOrderedMapDenial::Allocation(denial) => {
            crate::contracts::execution::denial::allocation_commit_error(
                TransactionCommitError::conflict(CommitConflict::new(
                    ConflictClass::ExecutionAllocationDenied { denial },
                )),
            )
        }
    }
}

struct StagedRemovals {
    entities: CascadeSet<EntityId>,
    /// Relations the author already removes or moves in this transaction.
    released: CascadeSet<RelationId>,
}

impl StagedRemovals {
    fn of(
        execution: &ExecutionRequest<'_, '_>,
        batches: &[WorkerIntentBatch],
    ) -> Result<Self, TransactionCommitError> {
        let mut removals = Self {
            entities: CascadeSet::default(),
            released: CascadeSet::default(),
        };
        for intent in batches.iter().flat_map(|batch| &batch.intents) {
            charge(execution, 1).map_err(request_denial)?;
            match intent {
                MutationIntent::Entity(EntityMutationIntent::Delete(delete)) => {
                    insert(&mut removals.entities, delete.entity_id, execution)?;
                }
                MutationIntent::Relation(RelationMutationIntent::Delete(delete)) => {
                    insert(&mut removals.released, delete.relation_id, execution)?;
                }
                MutationIntent::Relation(RelationMutationIntent::UpdateEndpoints(update)) => {
                    insert(&mut removals.released, update.relation_id, execution)?;
                }
                _ => {}
            }
        }
        Ok(removals)
    }
}

struct OwnedClosure {
    /// Every staged deletion plus every owned descendant.
    members: CascadeSet<EntityId>,
    /// Descendants reached through a cascading relation.
    children: CascadeSet<EntityId>,
}

impl OwnedClosure {
    fn discover(
        execution: &ExecutionRequest<'_, '_>,
        schema: &RelationalSchemaRegistry,
        view: &StructuralStateView<'_>,
        staged: &StagedRemovals,
        require_explicit: bool,
    ) -> Result<Self, TransactionCommitError> {
        let mut closure = Self {
            members: staged.entities.clone(),
            children: CascadeSet::default(),
        };
        let mut frontier = staged.entities.clone();
        while let Some((&owner, ())) = frontier.entry_at(0) {
            frontier
                .remove_for_request(&owner, *execution)
                .map_err(ordered_denial)?;
            visit_live_edges(execution, view, owner, false, |edge| {
                if staged.released.contains_key(&edge.relation_id) {
                    return Ok(());
                }
                let Ok(registration) = schema.relation_registration(edge.kind_id) else {
                    return Ok(());
                };
                let contracts = EndpointDeletionContracts::of(registration);
                if !contracts.cascades {
                    return Ok(());
                }
                if require_explicit || contracts.rejects_live_incidence {
                    return Err(restricted(edge.source, edge.relation_id, edge.kind_id).into());
                }
                insert(&mut closure.children, edge.source, execution)?;
                if insert(&mut closure.members, edge.source, execution)? {
                    insert(&mut frontier, edge.source, execution)?;
                }
                Ok(())
            })?;
        }
        Ok(closure)
    }

    /// Edges wholly inside the closure. An edge from outside that forbids
    /// deleting a child restricts the whole cascade.
    fn internal_relations(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        schema: &RelationalSchemaRegistry,
        view: &StructuralStateView<'_>,
        staged: &StagedRemovals,
    ) -> Result<CascadeSet<RelationId>, TransactionCommitError> {
        let mut internal = CascadeSet::default();
        for &child in self.children.keys() {
            for outgoing in [true, false] {
                visit_live_edges(execution, view, child, outgoing, |edge| {
                    let relation = edge.relation_id;
                    if staged.released.contains_key(&relation)
                        || schema.owner_native_private_kinds().contains(&edge.kind_id)
                    {
                        return Ok(());
                    }
                    let Ok(registration) = schema.relation_registration(edge.kind_id) else {
                        return Ok(());
                    };
                    let contracts = EndpointDeletionContracts::of(registration);
                    let inside = self.members.contains_key(&edge.source)
                        && self.members.contains_key(&edge.target);
                    let (restricts, remove) = contract_fold::incidence(
                        inside,
                        contracts.rejects_live_incidence,
                        contracts.needs_internal_removal(),
                    );
                    if restricts {
                        return Err(restricted(child, relation, edge.kind_id).into());
                    }
                    if remove {
                        insert(&mut internal, relation, execution)?;
                    }
                    Ok(())
                })?;
            }
        }
        Ok(internal)
    }

    fn into_batch(
        self,
        execution: &ExecutionRequest<'_, '_>,
        internal: CascadeSet<RelationId>,
        staged: &StagedRemovals,
    ) -> Result<FundedCascadeBatch, TransactionCommitError> {
        let children = || {
            self.children
                .keys()
                .filter(|child| !staged.entities.contains_key(child))
        };
        let count = internal
            .len()
            .checked_add(children().count())
            .ok_or_else(copy_overflow)?;
        let bytes = vec_bytes::<MutationIntent>(count)
            .and_then(|bytes| bytes.checked_add(copied_str_bytes(CASCADE_WORKER)));
        let memory = reserve_copy(execution, bytes)?;
        let mut batch = WorkerIntentBatch::new(CASCADE_WORKER);
        batch.intents = Vec::with_capacity(count);
        batch.intents.extend(internal.keys().map(|&relation_id| {
            MutationIntent::Relation(RelationMutationIntent::Delete(DeleteRelationIntent {
                relation_id,
            }))
        }));
        batch.intents.extend(children().map(|&entity_id| {
            MutationIntent::Entity(EntityMutationIntent::Delete(DeleteEntityIntent {
                entity_id,
            }))
        }));
        Ok(FundedCascadeBatch { batch, memory })
    }
}

fn visit_live_edges(
    execution: &ExecutionRequest<'_, '_>,
    view: &StructuralStateView<'_>,
    entity: EntityId,
    outgoing: bool,
    mut visit: impl FnMut(VisibleRelationMetadata) -> Result<(), TransactionCommitError>,
) -> Result<(), TransactionCommitError> {
    let prepare = |work, _| charge(execution, work).map_err(request_denial);
    for layer in view.relation_candidate_layers(entity, outgoing) {
        let mut candidates = layer.try_iter(prepare)?;
        while let Some(&relation) = candidates.try_next(prepare)? {
            if let Some(edge) = view.relation_metadata(relation)
                && entity == if outgoing { edge.source } else { edge.target }
            {
                visit(edge)?;
            }
        }
    }
    Ok(())
}

fn restricted(child: EntityId, blocking: RelationId, kind: KindId) -> CommitConflict {
    CommitConflict::new(ConflictClass::DeletionRestricted {
        child,
        blocking_relation: blocking,
        relation_kind_id: kind,
    })
}

/// Identify deleted children connected to the publication by retired owners.
/// The normalized plan already includes expanded edge deletions. A moved
/// edge still leaves the closure, but a deleted edge does not erase evidence
/// of the child's prior owner.
pub fn retirement_descendants(
    execution: &ExecutionRequest<'_, '_>,
    schema: &RelationalSchemaRegistry,
    before: &StructuralStateView<'_>,
    mut roots: BTreeSet<EntityId>,
    deleted_children: &BTreeSet<EntityId>,
    moved_edges: &BTreeSet<RelationId>,
) -> Result<BTreeSet<EntityId>, TransactionCommitError> {
    if roots.is_empty() || !declares_cascade(schema) {
        return Ok(BTreeSet::new());
    }
    let mut children = BTreeSet::new();
    while let Some(owner) = roots.pop_first() {
        visit_live_edges(execution, before, owner, false, |edge| {
            if deleted_children.contains(&edge.source)
                && !moved_edges.contains(&edge.relation_id)
                && schema
                    .relation_registration(edge.kind_id)
                    .is_ok_and(cascades)
                && children.insert(edge.source)
            {
                roots.insert(edge.source);
            }
            Ok(())
        })?;
    }
    Ok(children)
}
