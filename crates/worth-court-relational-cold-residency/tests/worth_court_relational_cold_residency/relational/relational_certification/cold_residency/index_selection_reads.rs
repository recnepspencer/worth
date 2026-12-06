//! Carried index selections survive cold reopen and checkpoint capture through public owners.
use super::{current_publications::create_entity, index_source::IndexRecipe};
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    history::BranchId,
    identity::KindId,
    indexes::{
        BoundedIndexParityMode, DerivedIndexBuildRequest, DerivedIndexDefinition,
        DerivedIndexGeneration, DerivedIndexId, DerivedIndexKind,
    },
    runtime::RelationalRuntime,
};
use worth_testkit_relational::{
    aspect_storage::{
        aspect_field_locator, aspect_key, field_key, publications::string_aspect_value,
    },
    cold_recovery::{capture_external_carrying, capture_external_checkpoint, update_entity},
    durable_medium::TestDurableMedium,
    durable_publication::durable_runtime,
};

/// Every expected generation is the one published for the main observation.
fn assert_selected(
    request: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    expected: &[&DerivedIndexGeneration],
) {
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    for generation in expected {
        assert_eq!(
            runtime
                .index_access()
                .read_published_generation_for_observation(
                    request,
                    generation.index_id,
                    &basis.observation()
                )
                .unwrap()
                .as_deref(),
            Some(*generation)
        );
    }
}

/// The actual native capture restored into an independent receiver.
fn restored(
    request: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    prior: &std::sync::Arc<
        worth_testkit_relational::durable_medium::immutable_members::ImmutableCheckpointMemberSource,
    >,
) -> RelationalRuntime {
    let (image, image_source) =
        worth_testkit_relational::cold_recovery::capture_external_carrying(request, runtime, prior);
    let medium = TestDurableMedium::new();
    let mut receiver = durable_runtime(&medium);
    receiver
        .durability_recovery()
        .restore_native_checkpoint(request, &image, image_source)
        .unwrap();
    receiver
}

#[test]
fn cold_checkpoint_preserves_carried_index_selection_and_reads_postings_without_a_full_warmup() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host);
    let fixture = IndexRecipe::carried(execution).reopen(execution);
    assert_eq!(
        fixture.runtime.observe_carried_index_checkpoint_image(),
        Some(fixture.member),
        "reopened carried index image starts undemanded"
    );
    let carried = fixture.carried.as_ref().unwrap();
    assert_selected(
        execution,
        &fixture.runtime,
        &[&*fixture.generation, &**carried],
    );
    let (_, basis) = fixture
        .runtime
        .observe_branch(&fixture.runtime.main_branch_identity())
        .unwrap();
    let view = fixture
        .runtime
        .read_truth()
        .project_observation(&basis.observation())
        .unwrap();
    let access = fixture.runtime.index_access();
    let lookup = access
        .prepare_entity_field_lookup(
            &view,
            fixture.index,
            KindId(1),
            &aspect_field_locator(aspect_key("name"), field_key("name")),
            execution,
        )
        .unwrap();
    let outcome = lookup
        .execute_prepared_entity_field_lookup(
            &string_aspect_value("matrix-index-updated"),
            2,
            BoundedIndexParityMode::Production,
            execution,
            || Ok::<_, ()>(()),
        )
        .unwrap();
    assert_eq!(outcome.candidate_entity_ids(), &[fixture.entity]);
}

#[test]
fn first_cold_fork_inherits_the_checkpointed_equality_selection() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let producer = durable_runtime(&TestDurableMedium::new());
    create_entity(execution, &producer, "indexed-row");
    let index = producer
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "cold-fork-name".into(),
            branch_scoped: true,
            unique_entity_kind: None,
            kind: DerivedIndexKind::EntityField {
                field_locator: aspect_field_locator(aspect_key("name"), field_key("name")),
            },
        })
        .unwrap()
        .index_id;
    let (_, basis) = producer
        .observe_branch(&producer.main_branch_identity())
        .unwrap();
    let built = producer.index_authority().build_for_basis(
        execution,
        DerivedIndexBuildRequest {
            source_commit_id: basis.observation().commit_id().unwrap(),
            branch_id: basis.identity().branch_id().clone(),
            index_ids: vec![index],
        },
        &basis,
    );
    assert!(built.failed_indexes.is_empty());

    let (checkpoint, members) = capture_external_checkpoint(execution, &producer);
    let mut runtime = durable_runtime(&TestDurableMedium::new());
    runtime
        .durability_recovery()
        .restore_native_checkpoint(execution, &checkpoint, members)
        .unwrap();
    assert!(runtime.observe_carried_index_checkpoint_image().is_some());

    let (_, main) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    let services = runtime.owner_component_services();
    let port = services.fork_port();
    let source = port.admit_retained_fork_source(&main).unwrap();
    let fork = BranchId("first-cold-fork".into());
    port.fork_retained_branch(execution, fork.clone(), source)
        .unwrap();
    let (_, fork) = runtime
        .observe_branch(&runtime.branch_identity(&fork).unwrap())
        .unwrap();

    let expected = &built.generations[0];
    assert_eq!(
        runtime
            .index_access()
            .read_published_generation_for_observation(
                execution,
                expected.index_id,
                &fork.observation()
            )
            .unwrap()
            .as_deref(),
        Some(expected),
        "the first fork must carry its source's exact equality generation",
    );
}

#[test]
fn checkpoint_keeps_index_selections_only_for_retained_historical_components() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let producer = durable_runtime(&TestDurableMedium::new());
    let entity = create_entity(execution, &producer, "original-indexed-row");
    let index = producer
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "retained-component-name".into(),
            kind: DerivedIndexKind::EntityField {
                field_locator: aspect_field_locator(aspect_key("name"), field_key("name")),
            },
            branch_scoped: true,
            unique_entity_kind: None,
        })
        .unwrap()
        .index_id;
    let (_, original) = producer
        .observe_branch(&producer.main_branch_identity())
        .unwrap();
    let commit = original.observation().commit_id().unwrap();
    let lease = producer.retain_component_basis(&original).unwrap();
    let built = producer.index_authority().build_for_basis(
        execution,
        DerivedIndexBuildRequest {
            source_commit_id: commit,
            branch_id: original.identity().branch_id().clone(),
            index_ids: vec![index],
        },
        &original,
    );
    assert!(built.failed_indexes.is_empty());
    let generation = built.generations[0].generation_id;
    drop(original);
    update_entity(execution, &producer, entity, "updated-indexed-row");

    let (checkpoint, source) = capture_external_checkpoint(execution, &producer);
    let inspected = checkpoint
        .inspect_carried_index_selections(execution, source.clone())
        .unwrap()
        .unwrap();
    assert!(inspected.all_bases_beside_roots);
    let basis = inspected
        .bases
        .iter()
        .find(|basis| basis.commit == commit)
        .expect("the retained root carries its exact index selection");
    assert_eq!(basis.bindings, [(index, generation)]);
    producer.release_component_basis(lease).unwrap();

    let mut recovered = durable_runtime(&TestDurableMedium::new());
    recovered
        .durability_recovery()
        .restore_native_checkpoint(execution, &checkpoint, source.clone())
        .unwrap();
    assert!(recovered.observe_carried_index_checkpoint_image().is_some());
    // Reclose before reading the index image, with the same head and no historical lease.
    let (recaptured, source) = capture_external_carrying(execution, &recovered, &source);
    let inspected = recaptured
        .inspect_carried_index_selections(execution, source)
        .unwrap()
        .unwrap();
    assert!(inspected.all_bases_beside_roots);
    assert_eq!(inspected.bases.len(), 1);
    assert_ne!(inspected.bases[0].commit, commit);
}

#[test]
fn complete_checkpoint_saves_the_selection_carried_to_its_current_root() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let producer = durable_runtime(&medium);
    let register = |name: &str, aspect: &str| {
        producer
            .index_authority()
            .register(DerivedIndexDefinition {
                index_id: DerivedIndexId(0),
                name: name.into(),
                branch_scoped: true,
                unique_entity_kind: None,
                kind: DerivedIndexKind::EntityField {
                    field_locator: aspect_field_locator(aspect_key(aspect), field_key(aspect)),
                },
            })
            .expect("index fixture has identity capacity")
            .index_id
    };
    let changed = register("complete-name", "name");
    let stable = register("complete-lifecycle", "lifecycle");
    let entity = create_entity(execution, &producer, "complete-index-value");
    let branch = BranchId("main".into());
    let (_, basis) = producer
        .observe_branch(&producer.main_branch_identity())
        .unwrap();
    let built = producer.index_authority().build_for_commit(
        execution,
        DerivedIndexBuildRequest {
            source_commit_id: basis.observation().commit_id().unwrap(),
            branch_id: branch.clone(),
            index_ids: vec![changed, stable],
        },
    );
    drop(basis);
    assert!(
        built.failed_indexes.is_empty(),
        "the actual producer must build both indexes"
    );
    let latest = |index| {
        producer
            .index_access()
            .read_latest_generation(execution, index, &branch)
            .unwrap()
            .unwrap()
    };
    let carried = latest(stable);
    // Only the name index changes: the lifecycle selection is carried forward.
    update_entity(execution, &producer, entity, "complete-index-updated");
    let current = latest(changed);
    assert_eq!(latest(stable), carried);
    assert!(carried.applicability.version_id < current.applicability.version_id);
    let (_, head_basis) = producer
        .observe_branch(&producer.main_branch_identity())
        .unwrap();
    let head_commit = head_basis.observation().commit_id().unwrap();
    drop(head_basis);
    let image = producer
        .durability_authority()
        .native_checkpoint_with_policy(execution, execution.allocation_policy(), worth_relational::facade::durability::RelationalCheckpointArtifactPolicy::ExternalMembers { current_members: &[], source: None })
        .unwrap();
    let inspected = image
        .inspect_carried_index_selections(
            execution,
            worth_testkit_relational::cold_recovery::members_source(&image),
        )
        .unwrap()
        .expect("the checkpoint emits the selection-carrying payload");
    assert_eq!(inspected.format_version, inspected.expected_format_version);
    assert_eq!(inspected.legacy_artifact_count, 0);
    assert!(
        inspected.all_bases_beside_roots,
        "a saved selection always sits beside its emitted root image"
    );
    let saved_basis = inspected
        .bases
        .iter()
        .find(|basis| basis.branch == branch && basis.commit == head_commit)
        .expect("the current root keeps its selection");
    assert_eq!(saved_basis.version, current.applicability.version_id);
    assert_eq!(
        saved_basis.bindings,
        vec![
            (changed, current.generation_id),
            (stable, carried.generation_id)
        ]
    );
    let medium = TestDurableMedium::new();
    let mut receiver = durable_runtime(&medium);
    receiver
        .durability_recovery()
        .restore_native_checkpoint(
            execution,
            &image,
            worth_testkit_relational::cold_recovery::members_source(&image),
        )
        .unwrap();
    assert_selected(execution, &receiver, &[&*current, &*carried]);
}

#[test]
fn reclose_before_any_image_demand_keeps_the_selections_the_image_carried() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host);
    // An actual reopened owner whose index image is installed and never demanded.
    let fixture = IndexRecipe::carried(execution).reopen(execution);
    let pending = fixture.runtime.observe_carried_index_checkpoint_image();
    assert_eq!(pending, Some(fixture.member));
    let carried = fixture.carried.as_ref().unwrap();
    let receiver = restored(execution, &fixture.runtime, &fixture.source);
    assert_eq!(
        fixture.runtime.observe_carried_index_checkpoint_image(),
        pending,
        "capture reads the original image without admitting it"
    );
    assert_selected(execution, &receiver, &[&*fixture.generation, &**carried]);
}
