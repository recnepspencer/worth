//! Expand staged owner deletions into the exact owned-child closure.
//!
//! The closure becomes ordinary staged deletions before plan normalization, so
//! footprint, lineage, integrity, publication and replay judge one explicit
//! plan. A refusal leaves the transaction's authored intents unchanged.
use std::collections::{BTreeMap, BTreeSet};
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::branch::structural_state::{
    StructuralStateView, VisibleRelationMetadata,
};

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
    schema: &RelationalSchemaRegistry,
    view: &StructuralStateView<'_>,
    staged: &[WorkerIntentBatch],
    require_explicit: bool,
) -> Result<Option<WorkerIntentBatch>, TransactionCommitError> {
    let staged = StagedRemovals::of(staged);
    if staged.entities.is_empty() || !declares_cascade(schema) {
        return Ok(None);
    }
    let closure = OwnedClosure::discover(execution, schema, view, &staged, require_explicit)?;
    if closure.children.is_empty() {
        return Ok(None);
    }
    let internal = closure.internal_relations(execution, schema, view, &staged)?;
    Ok(Some(closure.into_batch(internal, &staged)))
}

fn declares_cascade(schema: &RelationalSchemaRegistry) -> bool {
    schema.owner_relation_kinds().values().any(cascades)
}

fn cascades(registration: &RelationKindRegistration) -> bool {
    deletion_mode(registration) == Some(Mode::CascadeDeleteEntities)
}

fn deletion_mode(registration: &RelationKindRegistration) -> Option<Mode> {
    registration
        .relation_integrity
        .endpoint_deletion_integrity_contracts
        .first()
        .map(|contract| contract.mode)
}

/// Owned edges and edges that would refuse their endpoint's deletion are
/// removed explicitly. Every other internal edge leaves through its relation's
/// ordinary endpoint-deletion policy.
fn needs_removal(registration: &RelationKindRegistration) -> bool {
    matches!(
        deletion_mode(registration),
        Some(
            Mode::CascadeDeleteEntities
                | Mode::RejectDeleteWithLiveRelations
                | Mode::RequireRelationDeletionInSameCommit
        )
    )
}

struct StagedRemovals {
    entities: BTreeSet<EntityId>,
    /// Relations the author already removes or moves in this transaction.
    released: BTreeSet<RelationId>,
}

impl StagedRemovals {
    fn of(batches: &[WorkerIntentBatch]) -> Self {
        let mut removals = Self {
            entities: BTreeSet::new(),
            released: BTreeSet::new(),
        };
        for intent in batches.iter().flat_map(|batch| &batch.intents) {
            match intent {
                MutationIntent::Entity(EntityMutationIntent::Delete(delete)) => {
                    removals.entities.insert(delete.entity_id);
                }
                MutationIntent::Relation(RelationMutationIntent::Delete(delete)) => {
                    removals.released.insert(delete.relation_id);
                }
                MutationIntent::Relation(RelationMutationIntent::UpdateEndpoints(update)) => {
                    removals.released.insert(update.relation_id);
                }
                _ => {}
            }
        }
        removals
    }
}

struct OwnedClosure {
    /// Every staged deletion plus every owned descendant.
    members: BTreeSet<EntityId>,
    /// Descendants reached through a cascading relation.
    children: BTreeSet<EntityId>,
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
            children: BTreeSet::new(),
        };
        let mut frontier = staged.entities.clone();
        while let Some(owner) = frontier.pop_first() {
            for edge in live_edges(execution, view, owner, false)? {
                let owns = !staged.released.contains(&edge.relation_id)
                    && schema
                        .relation_registration(edge.kind_id)
                        .is_ok_and(cascades);
                if !owns {
                    continue;
                }
                if require_explicit {
                    // The draft must have settled this incumbent edge too.
                    // Refuse before adding a record outside the reviewed delta.
                    return Err(restricted(edge.source, edge.relation_id, edge.kind_id).into());
                }
                closure.children.insert(edge.source);
                if closure.members.insert(edge.source) {
                    frontier.insert(edge.source);
                }
            }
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
    ) -> Result<BTreeSet<RelationId>, TransactionCommitError> {
        let mut internal = BTreeSet::new();
        for child in &self.children {
            let mut incident = BTreeMap::<RelationId, VisibleRelationMetadata>::new();
            for outgoing in [true, false] {
                for edge in live_edges(execution, view, *child, outgoing)? {
                    incident.insert(edge.relation_id, edge);
                }
            }
            for (relation, edge) in incident {
                if staged.released.contains(&relation)
                    || schema.owner_native_private_kinds().contains(&edge.kind_id)
                {
                    continue;
                }
                let Ok(registration) = schema.relation_registration(edge.kind_id) else {
                    continue;
                };
                let inside =
                    self.members.contains(&edge.source) && self.members.contains(&edge.target);
                if inside && needs_removal(registration) {
                    internal.insert(relation);
                } else if !inside
                    && deletion_mode(registration) == Some(Mode::RejectDeleteWithLiveRelations)
                {
                    return Err(restricted(*child, relation, edge.kind_id).into());
                }
            }
        }
        Ok(internal)
    }

    fn into_batch(
        self,
        internal: BTreeSet<RelationId>,
        staged: &StagedRemovals,
    ) -> WorkerIntentBatch {
        let mut batch = WorkerIntentBatch::new(CASCADE_WORKER);
        batch.intents = internal
            .into_iter()
            .map(|relation_id| {
                MutationIntent::Relation(RelationMutationIntent::Delete(DeleteRelationIntent {
                    relation_id,
                }))
            })
            .chain(
                self.children
                    .into_iter()
                    .filter(|child| !staged.entities.contains(child))
                    .map(|entity_id| {
                        MutationIntent::Entity(EntityMutationIntent::Delete(DeleteEntityIntent {
                            entity_id,
                        }))
                    }),
            )
            .collect();
        batch
    }
}

fn live_edges(
    execution: &ExecutionRequest<'_, '_>,
    view: &StructuralStateView<'_>,
    entity: EntityId,
    outgoing: bool,
) -> Result<Vec<VisibleRelationMetadata>, TransactionCommitError> {
    let count = view.relation_candidate_count(entity, outgoing) as u64;
    charge(execution, count.saturating_add(1)).map_err(super::normalized_plan::request_denial)?;
    Ok(view
        .gather_relation_candidates(entity, outgoing)
        .into_iter()
        .filter_map(|relation| view.relation_metadata(relation))
        .filter(|edge| entity == if outgoing { edge.source } else { edge.target })
        .collect())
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
        for edge in live_edges(execution, before, owner, false)? {
            if deleted_children.contains(&edge.source)
                && !moved_edges.contains(&edge.relation_id)
                && schema
                    .relation_registration(edge.kind_id)
                    .is_ok_and(cascades)
                && children.insert(edge.source)
            {
                roots.insert(edge.source);
            }
        }
    }
    Ok(children)
}
