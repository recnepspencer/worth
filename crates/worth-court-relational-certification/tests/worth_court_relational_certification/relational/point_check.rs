//! Target-anchored authorization point checks (#777): equivalence with the
//! forward witness semantics, soundness of the retained read set, and work
//! bounded by the cheaper end of the path.
//!
//! Every world here is a real memory runtime over the shared certification
//! schema: entity kind 1 with a `name` field, relation kind 2.
mod bounded_work;
mod case_setup;
mod deny_differential;
mod equivalence;
mod freshness;
mod witness_model;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectKey, AspectValue, FieldKey, PortableRecordAspectPatch};
use worth_relational::facade::authorization::{
    RelationalAuthorizationPathPlan, RelationalAuthorizationPredicate,
    RelationalAuthorizationTraversal, RelationalAuthorizationTraversalDirection,
};
use worth_relational::facade::identity::{EntityId, KindId, PartitionId, RelationId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{
    CommitResult, CreateIntent, DeleteRelationIntent, EntityReference, EntitySpec, MutationIntent,
    RecordRef, RelationAspectCreateIntent, RelationMutationIntent, WorkerIntentBatch,
};
use worth_testkit_relational::aspect_storage::definition::aspect_field_locator;
use worth_testkit_relational::aspect_storage::publications::{
    begin_main_transaction, changed_entities, release_test_commit_snapshot,
};
use worth_testkit_relational::durable_publication::{batch_create, field_patch};

pub(super) const ENTITY_KIND: KindId = KindId(1);
pub(super) const RELATION_KIND: KindId = KindId(2);

fn traversal(
    direction: RelationalAuthorizationTraversalDirection,
) -> RelationalAuthorizationTraversal {
    RelationalAuthorizationTraversal::new(RELATION_KIND, ENTITY_KIND, ENTITY_KIND, direction)
}

fn forward() -> RelationalAuthorizationTraversal {
    traversal(RelationalAuthorizationTraversalDirection::Forward)
}

/// A `when` filter: the entity at `ordinal` must be named `name`.
fn named(ordinal: usize, name: &str) -> RelationalAuthorizationPredicate {
    RelationalAuthorizationPredicate::new(
        ordinal,
        ENTITY_KIND,
        aspect_field_locator(
            AspectKey::new("name").expect("name aspect"),
            FieldKey::new("name").expect("name field"),
        ),
        AspectValue::String(name.into()),
    )
}

/// `principal -forward->` `steps` times, with no filters.
fn forward_path(steps: usize) -> RelationalAuthorizationPathPlan {
    RelationalAuthorizationPathPlan::new((0..steps).map(|_| forward()), [])
}

pub(super) fn commit(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    batch: WorkerIntentBatch,
) -> CommitResult {
    let mut transaction = begin_main_transaction(runtime);
    transaction
        .push_batch(batch, execution.allocation_policy())
        .expect("the batch stages");
    let commit = transaction
        .commit(execution, runtime)
        .expect("the batch commits");
    release_test_commit_snapshot(runtime, &commit);
    commit
}

/// Named entities `{prefix}-{ordinal}`, created in one commit, in creation order.
pub(super) fn entities(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    prefix: &str,
    count: usize,
) -> Vec<EntityId> {
    (0..count)
        .map(|ordinal| entity(execution, runtime, &format!("{prefix}-{ordinal}")))
        .collect()
}

pub(super) fn entity(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    name: &str,
) -> EntityId {
    changed_entities(&commit(execution, runtime, batch_create(name)))[0]
}

/// Many named entities in one commit, for scale worlds. Order is not kept.
pub(super) fn crowd(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    prefix: &str,
    count: usize,
) -> Vec<EntityId> {
    let mut batch = WorkerIntentBatch::new(format!("crowd-{prefix}"));
    for ordinal in 0..count {
        let name = format!("{prefix}-{ordinal}");
        batch = batch.push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
            partition_id: PartitionId::main(),
            kind_id: ENTITY_KIND,
            client_key: name.as_str().into(),
            fields: field_patch("name", "name", &name),
        })));
    }
    changed_entities(&commit(execution, runtime, batch))
}

/// One relation per `(source, target)` pair, in one commit.
pub(super) fn relations(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    prefix: &str,
    edges: &[(EntityId, EntityId)],
) -> Vec<RelationId> {
    let mut batch = WorkerIntentBatch::new(format!("edges-{prefix}"));
    for (ordinal, (source, target)) in edges.iter().enumerate() {
        batch = batch.push(MutationIntent::Create(CreateIntent::RelationAspects(
            RelationAspectCreateIntent {
                partition_id: PartitionId::main(),
                kind_id: RELATION_KIND,
                client_key: ClientKey::raw(format!("{prefix}-{ordinal}")),
                source: EntityReference::Existing(*source),
                target: EntityReference::Existing(*target),
                aspect_patch: PortableRecordAspectPatch::new([]),
            },
        )));
    }
    commit(execution, runtime, batch)
        .changed_records
        .iter()
        .filter_map(|record| match record {
            RecordRef::Relation(relation) => Some(*relation),
            RecordRef::Entity(_) => None,
        })
        .collect()
}

pub(super) fn relation(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    key: &str,
    source: EntityId,
    target: EntityId,
) -> RelationId {
    relations(execution, runtime, key, &[(source, target)])[0]
}

pub(super) fn delete_relation(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    relation_id: RelationId,
) {
    commit(
        execution,
        runtime,
        WorkerIntentBatch::new("delete-relation").push(MutationIntent::Relation(
            RelationMutationIntent::Delete(DeleteRelationIntent { relation_id }),
        )),
    );
}

pub(super) fn current_snapshot(runtime: &RelationalRuntime) -> SnapshotHandle {
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .expect("main branch");
    runtime
        .snapshots()
        .snapshot_for_observation(&basis.observation())
        .expect("current snapshot")
}
