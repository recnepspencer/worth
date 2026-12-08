use crate::branch::root::capture::reconstruction_fixture::PartitionContentOracle as _;
#[cfg(test)]
use crate::durability::canonical_commit_artifact::checkpoint_body::copy_original_for_test;
use crate::tests::support::*;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::shared::SharedCanonicalCommitEnvelopeOwnerPort as _;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeFixturePort as _;

#[test]
fn publication_rejects_envelope_identity_drift_before_any_effect() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    let commit = create_entity_outcome(execution, &runtime, "publication-identity");
    let receipt = commit.commit.clone();
    let envelope = commit.publication().envelope.clone();
    let identity = runtime
        .branch_identity(&BranchId("main".to_owned()))
        .expect("main identity");
    let binding = runtime
        .admitted_branch_basis_for_identity(&identity)
        .expect("main binding");
    let before_cells = runtime.history.branch_cells_snapshot();
    let before_catalog = runtime.history.catalog_len();

    let mut mismatched_commit = copy_original_for_test(&envelope, execution);
    mismatched_commit.body_mut_for_test().commit.commit_id.0 += 100;
    let error = runtime
        .mvcc_publication_authority()
        .validate_versioned_publication_for_test(
            receipt.commit_id,
            &receipt,
            &binding,
            &mismatched_commit,
        )
        .expect_err("envelope commit identity drift must be denied");
    assert!(error.contains("envelope commit identity mismatch"));
    assert_eq!(runtime.history.branch_cells_snapshot(), before_cells);
    assert_eq!(runtime.history.catalog_len(), before_catalog);

    let mut mismatched_branch = copy_original_for_test(&envelope, execution);
    mismatched_branch.body_mut_for_test().branch_context = BranchId("other".to_owned());
    let error = runtime
        .mvcc_publication_authority()
        .validate_versioned_publication_for_test(
            receipt.commit_id,
            &receipt,
            &binding,
            &mismatched_branch,
        )
        .expect_err("envelope branch context drift must be denied");
    assert!(error.contains("envelope branch context mismatch"));
    assert_eq!(runtime.history.branch_cells_snapshot(), before_cells);
    assert_eq!(runtime.history.catalog_len(), before_catalog);
}

#[test]
fn prepared_publication_rejects_an_existing_envelope_before_any_effect() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    let committed = create_entity_outcome(execution, &runtime, "duplicate-catalog-envelope");
    let identity = runtime
        .branch_identity(&BranchId("main".to_owned()))
        .expect("main identity");
    let binding = runtime
        .admitted_branch_basis_for_identity(&identity)
        .expect("main binding");
    let selected_branch_state = runtime
        .selected_branch_state(&binding)
        .expect("current binding selects its committed root");
    let schema_registry = runtime.config.schema.registry.clone();
    let before_cells = runtime.history.branch_cells_snapshot();
    let before_catalog = runtime.history.catalog_len();
    let preparation_runtime = runtime.preparation_runtime_snapshot();
    let committed_partitions = std::collections::BTreeMap::new();
    let delta = crate::storage::RelationalPublishedPartitionDelta::from_committed_partitions(
        &committed_partitions,
    );

    let error = preparation_runtime
        .prepare_commit_publication(
            execution,
            committed.commit.commit_id,
            committed.commit.clone(),
            &binding,
            &selected_branch_state,
            delta,
            committed.publication().envelope.clone().into_arc(),
            &schema_registry,
            None,
        )
        .err()
        .expect("an existing envelope must fail the real prepared-publication court");

    assert!(
        matches!(error, crate::mvcc::PublicationPreparationDenial::Invalid(detail) if detail.contains("DuplicateCommit"))
    );
    assert_eq!(runtime.history.branch_cells_snapshot(), before_cells);
    assert_eq!(runtime.history.catalog_len(), before_catalog);
}

#[test]
fn root_capture_sabotage_leaves_storage_index_history_and_reference_unchanged() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    let committed = create_entity_outcome(execution, &runtime, "root-capture-sabotage");
    let current_receipt = committed.commit.clone();
    let identity = runtime
        .branch_identity(&BranchId("main".to_owned()))
        .expect("main identity");
    let binding = runtime
        .admitted_branch_basis_for_identity(&identity)
        .expect("main binding");
    let commit_id = runtime.history.preview_next_commit_id();
    let version_id = runtime.history.preview_next_version_id_for_test();
    let mut future_envelope = copy_original_for_test(&committed.publication().envelope, execution);
    future_envelope.body_mut_for_test().commit = crate::history::data::RelationalCommitReceipt {
        commit_id,
        version_id,
        branch_id: BranchId("main".to_owned()),
        parents: crate::history::data::ReceiptParents::single(current_receipt.commit_id),
    };

    let partition_id = *runtime
        .partitions
        .partition_ids()
        .first()
        .expect("the committed entity installs one partition");
    let mut malformed_partition = runtime
        .partitions
        .acquire()
        .try_full_partition(partition_id)
        .expect("committed partition is resident")
        .expect("committed partition")
        .clone();
    malformed_partition.entity_arena.aspect_versions[0]
        .insert(crate::symbols::data::Symbol(u32::MAX), 1);
    let mut journal = crate::storage::overlay::PartitionMutationJournal::default();
    journal.entity_slots.insert(0);
    let committed_partitions =
        std::collections::BTreeMap::from([(partition_id, (malformed_partition, journal))]);
    let delta = crate::storage::RelationalPublishedPartitionDelta::from_committed_partitions(
        &committed_partitions,
    );

    let before_storage = runtime
        .acquire_partition_edition()
        .resident_full()
        .expect("resident fixture has Full custody")
        .entries()
        .map(|(id, partition)| {
            (
                id,
                partition
                    .partition_content_digest_for_test(
                        &runtime.services.symbols.interner_snapshot(),
                    )
                    .expect("installed storage symbols resolve"),
            )
        })
        .collect::<Vec<_>>();
    let before_cells = runtime.history.branch_cells_snapshot();
    let before_catalog = runtime.history.catalog_len();
    let before_envelopes = runtime.history.recorded_commit_envelope_count();
    let before_patch_index = runtime.history.recorded_patch_position_count_for_test();
    let before_sequences = runtime.history.reserved_sequence_floors_for_test();

    let selected_branch_state = runtime
        .selected_branch_state(&binding)
        .expect("current binding must select a root");
    let schema_registry = runtime.config.schema.registry.clone();
    let preparation_runtime = runtime.preparation_runtime_snapshot();
    let error = preparation_runtime
        .prepare_commit_publication(
            execution,
            commit_id,
            future_envelope.body_mut_for_test().commit.clone(),
            &binding,
            &selected_branch_state,
            delta,
            std::sync::Arc::new(future_envelope),
            &schema_registry,
            None,
        )
        .err()
        .expect("the unresolved owner symbol sabotages root capture");
    assert!(
        matches!(error, crate::mvcc::PublicationPreparationDenial::Invalid(detail) if detail.contains("UnresolvedContentSymbol"))
    );
    let after_storage = runtime
        .acquire_partition_edition()
        .resident_full()
        .expect("resident fixture has Full custody")
        .entries()
        .map(|(id, partition)| {
            (
                id,
                partition
                    .partition_content_digest_for_test(
                        &runtime.services.symbols.interner_snapshot(),
                    )
                    .expect("failed preparation cannot corrupt installed storage"),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(after_storage, before_storage);
    assert_eq!(runtime.history.branch_cells_snapshot(), before_cells);
    assert_eq!(runtime.history.catalog_len(), before_catalog);
    assert_eq!(
        runtime.history.recorded_commit_envelope_count(),
        before_envelopes
    );
    assert_eq!(
        runtime.history.recorded_patch_position_count_for_test(),
        before_patch_index
    );
    assert_eq!(
        runtime.history.reserved_sequence_floors_for_test(),
        before_sequences
    );
}

#[test]
fn production_commit_root_capture_sabotage_precedes_durable_append_and_all_effects() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    create_entity_outcome(execution, &runtime, "root-capture-production-anchor");
    let before_storage = runtime
        .acquire_partition_edition()
        .resident_full()
        .expect("resident fixture has Full custody")
        .entries()
        .map(|(id, partition)| {
            (
                id,
                partition
                    .partition_content_digest_for_test(
                        &runtime.services.symbols.interner_snapshot(),
                    )
                    .expect("installed storage symbols resolve"),
            )
        })
        .collect::<Vec<_>>();
    let before_cells = runtime.history.branch_cells_snapshot();
    let before_catalog = runtime.history.catalog_len();
    let before_durable = runtime.durable_log().len();
    let before_envelopes = runtime.history.recorded_commit_envelope_count();
    let before_patch_index = runtime.history.recorded_patch_position_count_for_test();
    let before_sequences = runtime.history.reserved_sequence_floors_for_test();

    runtime.history.sabotage_next_root_capture_for_test();
    let mut transaction = test_owner_begin_transaction_for_main(&runtime);
    transaction
        .push_batch(
            batch_create("root-capture-production-sabotage"),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("test staging stays within configured resource budgets");
    let error = transaction
        .commit(execution, &runtime)
        .expect_err("the test-only root court must reject the real commit path");
    assert!(format!("{error:?}").contains("UnresolvedContentSymbol"));

    let after_storage = runtime
        .acquire_partition_edition()
        .resident_full()
        .expect("resident fixture has Full custody")
        .entries()
        .map(|(id, partition)| {
            (
                id,
                partition
                    .partition_content_digest_for_test(
                        &runtime.services.symbols.interner_snapshot(),
                    )
                    .expect("failed publication cannot corrupt installed storage"),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(after_storage, before_storage);
    assert_eq!(runtime.history.branch_cells_snapshot(), before_cells);
    assert_eq!(runtime.history.catalog_len(), before_catalog);
    assert_eq!(runtime.durable_log().len(), before_durable);
    assert_eq!(
        runtime.history.recorded_commit_envelope_count(),
        before_envelopes
    );
    assert_eq!(
        runtime.history.recorded_patch_position_count_for_test(),
        before_patch_index
    );
    assert_eq!(
        runtime.history.reserved_sequence_floors_for_test(),
        before_sequences
    );
}

#[test]
fn new_partition_publication_reuses_every_prior_region() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    create_entity_outcome(execution, &runtime, "prior-main-region");
    let identity = runtime
        .branch_identity(&BranchId("main".to_owned()))
        .expect("main branch identity exists");
    let scope =
        crate::facade::inspection::RelationalMvccCostScope::capture(&runtime, vec![identity]);

    create_entity_in_partition(execution, &runtime, "new-partition-region", PartitionId(29));
    let costs = runtime
        .observe_mvcc_cost(execution, &scope)
        .expect("main sharing remains inspectable")
        .sharing_cost_delta();

    assert_eq!(costs.publication_touched_region_count, 1);
    assert_eq!(costs.publication_reused_region_count, 1);
}
