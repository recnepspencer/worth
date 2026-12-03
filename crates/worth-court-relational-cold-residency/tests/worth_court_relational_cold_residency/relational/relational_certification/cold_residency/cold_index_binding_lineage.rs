//! A cold exact selection must join its retained index to the branch's lineage.
use super::checkpoint_wire_fixture::{array, field, replace_field, rows, CHECKPOINT_MAGIC};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest};
use worth_relational::facade::{
    durability::{RelationalDurableMemberLocator, RelationalNativeCheckpoint},
    history::BranchId,
    indexes::{
        DerivedIndexBuildRequest, DerivedIndexDefinition, DerivedIndexGeneration,
        DerivedIndexGenerationId, DerivedIndexId, DerivedIndexKind,
    },
    mvcc::RelationalTransactionIntent,
    runtime::RelationalRuntime,
    storage::RelationalStorageUnavailableCause,
    transactions::RelationalExecutionDenialCause,
};
use worth_testkit_relational::{
    aspect_storage::{
        aspect_field_locator, aspect_key, field_key, publications::release_test_commit_snapshot,
    },
    cold_recovery::{capture_external_carrying, capture_external_checkpoint, members_source},
    durable_medium::immutable_members::ImmutableCheckpointMemberSource,
    durable_publication::{batch_create, memory_runtime},
    shared_relational_certification_test_execution_policy::serial_request,
};

#[test]
fn cold_index_binding_keeps_the_authoring_scope_across_a_retired_fork() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let mut producer = producer(execution);
    let main = BranchId("main".into());
    let index = scoped_index(&producer);
    let generation = build_at_head(execution, &producer, index, main.clone());
    let mid = fork(execution, &producer, &main, "mid");
    let leaf = fork(execution, &producer, &mid, "leaf");
    let mid_identity = producer.branch_identity(&mid).unwrap();
    producer.delete_branch(execution, &mid_identity).unwrap();
    assert!(producer.branch_identity(&mid).is_err());

    assert_binding_survives_reclose(execution, &producer, &leaf, &generation);
}

#[test]
fn cold_index_binding_keeps_a_non_authoring_scope_across_a_retired_fork() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let mut producer = producer(execution);
    let main = BranchId("main".into());
    let grandmid = fork(execution, &producer, &main, "grandmid");
    let index = scoped_index(&producer);
    let generation = build_at_head(execution, &producer, index, grandmid.clone());
    assert_eq!(generation.applicability.branch_id, grandmid);
    let mid = fork(execution, &producer, &grandmid, "mid");
    let leaf = fork(execution, &producer, &mid, "leaf");
    let mid_identity = producer.branch_identity(&mid).unwrap();
    producer.delete_branch(execution, &mid_identity).unwrap();
    assert!(producer.branch_identity(&mid).is_err());

    assert_binding_survives_reclose(execution, &producer, &leaf, &generation);
}

#[test]
fn cold_index_binding_rejects_a_sibling_generation() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let producer = producer(execution);
    let main = BranchId("main".into());
    let sibling = fork(execution, &producer, &main, "sibling");
    let selected = fork(execution, &producer, &main, "selected");
    advance(execution, &producer, &sibling, "sibling-edit");
    advance(execution, &producer, &selected, "selected-edit");
    let index = scoped_index(&producer);
    let foreign = build_at_head(execution, &producer, index, sibling);
    let lawful = build_at_head(execution, &producer, index, selected);

    assert_binding_rejected(execution, &producer, &lawful, &foreign);
}

#[test]
fn cold_index_binding_rejects_a_source_generation_after_the_fork_point() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let producer = producer(execution);
    let main = BranchId("main".into());
    let fork = fork(execution, &producer, &main, "fork");
    advance(execution, &producer, &main, "post-fork-source-edit");
    advance(execution, &producer, &fork, "fork-edit");
    let index = scoped_index(&producer);
    let foreign = build_at_head(execution, &producer, index, main);
    let lawful = build_at_head(execution, &producer, index, fork);

    assert_binding_rejected(execution, &producer, &lawful, &foreign);
}

#[test]
fn cold_index_binding_rejects_a_child_scope_at_the_shared_fork_commit() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let producer = producer(execution);
    let main = BranchId("main".into());
    let fork = fork(execution, &producer, &main, "child");
    let index = scoped_index(&producer);
    let lawful = build_at_head(execution, &producer, index, main);
    let foreign = build_at_head(execution, &producer, index, fork);
    assert_eq!(foreign.source_commit_id, lawful.source_commit_id);

    assert_binding_rejected(execution, &producer, &lawful, &foreign);
}

fn producer(execution: &ExecutionRequest<'_, '_>) -> RelationalRuntime {
    let runtime = memory_runtime();
    advance(execution, &runtime, &BranchId("main".into()), "fork-anchor");
    runtime
}

fn advance(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    branch: &BranchId,
    name: &str,
) {
    let identity = runtime.branch_identity(branch).unwrap();
    let (_, basis) = runtime.observe_branch(&identity).unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    transaction
        .push_batch(batch_create(name), execution.allocation_policy())
        .unwrap();
    let outcome = transaction.commit(execution, runtime).unwrap();
    release_test_commit_snapshot(runtime, &outcome);
}

fn fork(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    parent: &BranchId,
    name: &str,
) -> BranchId {
    let branch = BranchId(name.into());
    let (_, source) = runtime.observe_fork_source(parent).unwrap();
    runtime
        .fork_branch(execution, branch.clone(), source)
        .unwrap();
    branch
}

fn scoped_index(runtime: &RelationalRuntime) -> DerivedIndexId {
    runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "checkpoint-name".into(),
            kind: DerivedIndexKind::EntityField {
                field_locator: aspect_field_locator(aspect_key("name"), field_key("name")),
            },
            branch_scoped: true,
            unique_entity_kind: None,
        })
        .unwrap()
        .index_id
}

fn build_at_head(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    index: DerivedIndexId,
    branch: BranchId,
) -> DerivedIndexGeneration {
    let identity = runtime.branch_identity(&branch).unwrap();
    let (_, basis) = runtime.observe_branch(&identity).unwrap();
    let mut built = runtime.index_authority().build_for_basis(
        execution,
        DerivedIndexBuildRequest {
            source_commit_id: basis.observation().commit_id().unwrap(),
            branch_id: branch,
            index_ids: vec![index],
        },
        &basis,
    );
    assert!(built.failed_indexes.is_empty(), "{built:?}");
    built.generations.pop().unwrap()
}

fn assert_binding_survives_reclose(
    execution: &ExecutionRequest<'_, '_>,
    producer: &RelationalRuntime,
    branch: &BranchId,
    generation: &DerivedIndexGeneration,
) {
    let (checkpoint, source) = capture_external_checkpoint(execution, producer);
    let runtime = reopen(execution, &checkpoint, source.clone());
    let selection = read_selection(execution, &runtime, &source, branch, generation.index_id);
    assert_eq!(selection.unwrap().as_deref(), Some(generation));

    let cold_source = members_source(&checkpoint);
    let cold = reopen(execution, &checkpoint, cold_source.clone());
    let (carried, carry_source) = capture_external_carrying(execution, &cold, &cold_source);
    let receiver = reopen(execution, &carried, carry_source.clone());
    let selection = read_selection(
        execution,
        &receiver,
        &carry_source,
        branch,
        generation.index_id,
    );
    assert_eq!(selection.unwrap().as_deref(), Some(generation));
}

fn assert_binding_rejected(
    execution: &ExecutionRequest<'_, '_>,
    producer: &RelationalRuntime,
    lawful: &DerivedIndexGeneration,
    foreign: &DerivedIndexGeneration,
) {
    assert_ne!(
        foreign.applicability.branch_id,
        lawful.applicability.branch_id
    );
    assert_eq!(foreign.index_id, lawful.index_id);
    assert_eq!(
        foreign.applicability.schema_version,
        lawful.applicability.schema_version
    );
    assert!(foreign.applicability.version_id <= lawful.applicability.version_id);

    let (checkpoint, source) = capture_external_checkpoint(execution, producer);
    let runtime = reopen(execution, &checkpoint, source.clone());
    let branch = &lawful.applicability.branch_id;
    let admitted = read_selection(execution, &runtime, &source, branch, lawful.index_id).unwrap();
    assert_eq!(admitted.as_deref(), Some(lawful));

    let (malformed, source) = rebind_checkpoint(&checkpoint, lawful, foreign);
    let runtime = reopen(execution, &malformed, source.clone());
    let denial = read_selection(execution, &runtime, &source, branch, lawful.index_id).unwrap_err();
    assert!(
        matches!(
            denial,
            RelationalExecutionDenialCause::StorageUnavailable(failure)
                if failure.cause == RelationalStorageUnavailableCause::Damaged
        ),
        "{denial:?}"
    );
}

/// Change only the basis binding and its member locator. Generation bytes,
/// including their individual digests, come from the original writer.
fn rebind_checkpoint(
    checkpoint: &RelationalNativeCheckpoint,
    lawful: &DerivedIndexGeneration,
    foreign: &DerivedIndexGeneration,
) -> (
    RelationalNativeCheckpoint,
    Arc<ImmutableCheckpointMemberSource>,
) {
    let mut source = members_source(checkpoint);
    let members = &mut Arc::get_mut(&mut source).unwrap().members;
    let payload = checkpoint.bytes().strip_prefix(CHECKPOINT_MAGIC).unwrap();
    let manifest = field(payload, "manifest");
    let locator: RelationalDurableMemberLocator =
        rmp_serde::from_slice(field(manifest, "derived_indexes")).unwrap();
    const INDEX_MEMBER_HEADER: &[u8] = b"WORTH-REL-MBR1\n\x00\x01\x02";
    let member = members[&locator].bytes();
    let mut sections = rows(member.strip_prefix(INDEX_MEMBER_HEADER).unwrap());
    let delta = sections[1];
    let generations: Vec<DerivedIndexGenerationId> =
        rmp_serde::from_slice(field(delta, "generation_ids")).unwrap();
    assert!(generations.contains(&foreign.generation_id));

    let mut bases = rows(field(delta, "bases"));
    let basis = bases
        .iter_mut()
        .find(|basis| {
            let branch: BranchId = rmp_serde::from_slice(field(basis, "branch")).unwrap();
            let version: worth_relational::facade::identity::VersionId =
                rmp_serde::from_slice(field(basis, "version")).unwrap();
            branch == lawful.applicability.branch_id && version == lawful.applicability.version_id
        })
        .unwrap();
    let changed = rebind_basis(basis, lawful, foreign.generation_id);
    *basis = &changed;
    let delta = replace_field(delta, "bases", &array(&bases));
    sections[1] = &delta;
    let member = [INDEX_MEMBER_HEADER, &array(&sections)].concat();
    let locator = RelationalDurableMemberLocator {
        sha256: Sha256::digest(&member).into(),
        length: member.len() as u64,
    };
    members.insert(
        locator,
        ExecutionImmutableBytes::from_external_bytes(Arc::new(member.into_boxed_slice())),
    );
    let manifest = replace_field(
        manifest,
        "derived_indexes",
        &rmp_serde::to_vec_named(&locator).unwrap(),
    );
    let payload = replace_field(payload, "manifest", &manifest);
    (
        RelationalNativeCheckpoint::from_untrusted_bytes([CHECKPOINT_MAGIC, &payload].concat()),
        source,
    )
}

fn rebind_basis(
    basis: &[u8],
    lawful: &DerivedIndexGeneration,
    replacement: DerivedIndexGenerationId,
) -> Vec<u8> {
    let mut bindings: Vec<(DerivedIndexId, DerivedIndexGenerationId)> =
        rmp_serde::from_slice(field(basis, "bindings")).unwrap();
    let (_, generation) = bindings
        .iter_mut()
        .find(|(index, _)| *index == lawful.index_id)
        .unwrap();
    assert_eq!(*generation, lawful.generation_id);
    *generation = replacement;
    replace_field(basis, "bindings", &rmp_serde::to_vec(&bindings).unwrap())
}

fn reopen(
    execution: &ExecutionRequest<'_, '_>,
    checkpoint: &RelationalNativeCheckpoint,
    source: Arc<ImmutableCheckpointMemberSource>,
) -> RelationalRuntime {
    let mut runtime = memory_runtime();
    runtime
        .durability_recovery()
        .restore_native_checkpoint(execution, checkpoint, source.clone())
        .unwrap();
    let member = runtime.observe_carried_index_checkpoint_image().unwrap();
    assert!(!source.member_reads.lock().unwrap().contains(&member));
    runtime
}

fn read_selection(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    source: &ImmutableCheckpointMemberSource,
    branch: &BranchId,
    index: DerivedIndexId,
) -> Result<Option<Arc<DerivedIndexGeneration>>, RelationalExecutionDenialCause> {
    let member = runtime.observe_carried_index_checkpoint_image().unwrap();
    let identity = runtime.branch_identity(branch).unwrap();
    let (_, basis) = runtime.observe_branch(&identity).unwrap();
    assert!(!source.member_reads.lock().unwrap().contains(&member));
    let observed = runtime
        .index_access()
        .read_published_generation_for_observation(execution, index, &basis.observation());
    let reads = source.member_reads.lock().unwrap();
    assert!(reads.contains(&member));
    assert!(
        reads.iter().all(|locator| {
            !source.members[locator]
                .bytes()
                .starts_with(b"WORTH-REL-REG10\n")
        }),
        "reopen and first index demand must leave region pages cold"
    );
    observed
}
