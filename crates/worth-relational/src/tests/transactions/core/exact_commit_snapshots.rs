use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::basis_reads::VisibilityProjectionViewFixturePort as _;
use crate::facade::history::{BranchId, CommitId};
use crate::facade::runtime::RelationalRetainedCommitSnapshotDenialKind;
use crate::tests::support::*;

#[test]
fn pinned_commit_reads_live_authoring_head_after_fork_retirement_is_reclaimed() {
    use super::snapshot_and_retention::ColdRetentionCompanion;
    use crate::facade::{runtime::RelationalRuntimeApi, schema::RelationalSchemaRegistry};
    use std::sync::Arc;

    let host = crate::test_execution_policy::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&host);
    let (registry, source) = managed_cache_schema();
    let mut runtime = RelationalRuntimeApi::builder()
        .schema_registry(registry)
        .managed_index_source(source)
        .build()
        .unwrap();
    runtime
        .prepare_initial_schema_installation()
        .unwrap()
        .install_with_managed_sources(RelationalSchemaRegistry::new(), vec![], vec![])
        .unwrap();
    let _registration = runtime
        .publication_companion_port()
        .begin_required_registration()
        .unwrap()
        .activate(Arc::new(ColdRetentionCompanion::default()))
        .unwrap();
    let original = create_entity_outcome(&execution, &runtime, "main-value");
    let inherited = original.commit.commit_id;
    let entity = changed_entities(&original)[0];
    release_test_commit_snapshot(&runtime, &original);

    let feature = create_branch_from_main(&runtime, "pinned-feature");
    let child = update_entity_on_branch(
        &execution,
        &runtime,
        entity,
        "feature-value",
        feature.clone(),
    );
    release_test_commit_snapshot(&runtime, &child);
    let (_, selected) = runtime
        .observe_branch(&runtime.branch_identity(&feature).unwrap())
        .unwrap();
    let observed = selected.observation();
    assert_eq!(observed.commit_id(), Some(child.commit.commit_id));

    let retired = runtime.history.retain_historical_root(inherited).unwrap();
    assert!(retired.is_some());
    drop(retired);
    runtime.run_branch_root_reclamation_pass();
    assert!(runtime
        .history
        .retain_historical_root(inherited)
        .unwrap()
        .is_none());

    let pinned = runtime
        .pin_commit_observation(execution, &observed, inherited)
        .expect("the inherited commit still has its exact live authoring root");
    let record = runtime
        .entity_record_at_pinned_commit(&execution, &pinned, entity)
        .unwrap()
        .expect("the entity exists in the pinned root");
    assert_eq!(read_entity_name(&record).as_deref(), Some("main-value"));
}

#[test]
fn exact_commit_snapshot_survives_later_update_and_delete_without_reconstruction() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    let created = create_entity_outcome(execution, &runtime, "before");
    let entity = changed_entities(&created)[0];
    let created_commit = created.commit.clone();
    let updated = update_entity(execution, &runtime, entity, "after");
    let updated_commit = updated.commit.clone();
    let runtime_instance_id = runtime.runtime_instance_id();

    runtime.performance_access().reset_counters();
    let created_observation = runtime
        .snapshots()
        .retained_snapshot_for_commit(runtime_instance_id, &created_commit)
        .expect("created commit publication remains retained");
    let counters = runtime.performance_access().counters();
    assert_eq!(counters.visibility_cache_miss_reconstructions, 0);
    assert!(counters.visibility_exact_state_materializations <= 1);
    assert_eq!(created_observation.commit(), &created_commit);
    assert_eq!(
        created_observation.snapshot_handle().version_id(),
        created_commit.version_id
    );
    let created_record = runtime
        .read_truth()
        .project_snapshot(created_observation.snapshot_handle())
        .expect("retained handle resolves")
        .all_authoritative_entity_records_for_test(execution)
        .expect("read request remains live")
        .into_iter()
        .find(|record| record.entity_id == entity)
        .expect("entity existed at creation commit");
    assert_eq!(read_entity_name(&created_record), Some("before".to_owned()));

    let deleted = delete_entity(execution, &runtime, entity);
    let updated_observation = runtime
        .snapshots()
        .retained_snapshot_for_commit(runtime_instance_id, &updated_commit)
        .expect("updated commit publication remains retained after deletion");
    let updated_record = runtime
        .read_truth()
        .project_snapshot(updated_observation.snapshot_handle())
        .expect("retained update handle resolves")
        .all_authoritative_entity_records_for_test(execution)
        .expect("read request remains live")
        .into_iter()
        .find(|record| record.entity_id == entity)
        .expect("entity existed at update commit");
    assert_eq!(read_entity_name(&updated_record), Some("after".to_owned()));
    assert!(runtime
        .read_truth()
        .try_project_historical_version(runtime.current_version_id())
        .unwrap()
        .all_authoritative_entity_records_for_test(execution,)
        .expect("read request remains live")
        .into_iter()
        .all(|record| record.entity_id != entity));
    release_test_commit_snapshot(&runtime, &created);
    release_test_commit_snapshot(&runtime, &updated);
    release_test_commit_snapshot(&runtime, &deleted);
}

#[test]
fn exact_commit_snapshot_rejects_foreign_runtime_branch_and_commit_identity() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    let created = create_entity_outcome(execution, &runtime, "owned");
    let runtime_instance_id = runtime.runtime_instance_id();

    let foreign_runtime = runtime_with_test_schema();
    let foreign = foreign_runtime
        .snapshots()
        .retained_snapshot_for_commit(runtime_instance_id, &created.commit)
        .expect_err("foreign runtime identity must be denied first");
    assert_eq!(
        foreign.kind(),
        RelationalRetainedCommitSnapshotDenialKind::ForeignRuntime
    );

    let mut wrong_branch = created.commit.clone();
    wrong_branch.branch_id = BranchId("foreign-branch".to_owned());
    let branch_denial = runtime
        .snapshots()
        .retained_snapshot_for_commit(runtime_instance_id, &wrong_branch)
        .expect_err("branch substitution must be denied");
    assert_eq!(
        branch_denial.kind(),
        RelationalRetainedCommitSnapshotDenialKind::BranchMismatch
    );

    let mut wrong_commit = created.commit.clone();
    wrong_commit.parents = wrong_commit
        .parents
        .followed_by(CommitId(u64::MAX))
        .unwrap();
    let commit_denial = runtime
        .snapshots()
        .retained_snapshot_for_commit(runtime_instance_id, &wrong_commit)
        .expect_err("partial commit-reference equality must be denied");
    assert_eq!(
        commit_denial.kind(),
        RelationalRetainedCommitSnapshotDenialKind::CommitMismatch
    );
    release_test_commit_snapshot(&runtime, &created);
}

#[test]
fn exact_commit_snapshot_capacity_defers_movement_until_explicit_release() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = RelationalRuntimeApi::builder()
        .schema_registry(test_schema_registry())
        .publication(PublicationConfig {
            coherent_publication_required: true,
            max_patch_records_per_commit: None,
            max_published_snapshot_handles: Some(1),
            max_active_snapshot_handles: Some(4_096),
            max_transaction_savepoints: 8,
            max_prepared_candidates: Some(8),
        })
        .build()
        .expect("valid native runtime configuration");
    let first = create_entity_outcome(execution, &runtime, "first");
    let version_before = runtime.current_version_id();
    let basis = crate::tests::support::test_owner_main_basis(&runtime).unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(
            &basis,
            crate::facade::mvcc::RelationalTransactionIntent::ordinary(),
        )
        .unwrap();
    transaction
        .push_batch(
            batch_create("second"),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .unwrap();
    assert!(matches!(
        transaction.commit(execution, &runtime),
        Err(crate::facade::transactions::TransactionCommitError::PublicationDeferred {
            deferred:
                crate::facade::mvcc::RelationalPublicationDeferred::PublishedSnapshotCapacityExhausted {
                    maximum_handles: 1
                },
            ..
        })
    ));
    assert_eq!(runtime.current_version_id(), version_before);
    runtime
        .read_truth()
        .project_snapshot(&first.snapshot)
        .expect("capacity denial cannot invalidate the retained publication");

    runtime
        .snapshots()
        .release_snapshot(&first.snapshot)
        .unwrap();
    create_entity(execution, &runtime, "second");
    let runtime_instance_id = runtime.runtime_instance_id();

    runtime.performance_access().reset_counters();
    let denial = runtime
        .snapshots()
        .retained_snapshot_for_commit(runtime_instance_id, &first.commit)
        .expect_err("explicitly released publication must not reconstruct");
    let counters = runtime.performance_access().counters();

    assert_eq!(
        denial.kind(),
        RelationalRetainedCommitSnapshotDenialKind::SnapshotNotRetained
    );
    assert_eq!(counters.visibility_cache_miss_reconstructions, 0);
}
