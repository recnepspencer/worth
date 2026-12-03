use worth_relational_durability::internal_port::durability::data::recovery_plan::RecoveryPlanFieldsFixturePort as _;
use worth_relational_durability::internal_port::durability::migration::readmitted_canonical_commit::ReadmittedCanonicalCommitOwnerPort as _;
use super::*;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyFieldsPort as _;
use worth_relational_contracts::internal_port::branch::target::RelationalBranchTargetOwnerPort as _;

#[test]
fn checkpoint_recovery_rejects_foreign_branch_target_substitution() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let medium = OwnedTestDurableMedium::new();
    let runtime = durable_runtime_for_medium(&medium);
    create_entity_outcome(execution, &runtime, "lineage-seed");
    let feature = create_branch_from_main(&runtime, "feature");
    create_entity_outcome_on_branch(execution, &runtime, "feature-only", feature.clone());
    create_entity_outcome(execution, &runtime, "main-only");
    capture_and_file_checkpoint(execution, &runtime, &medium);
    let mut plan = medium
        .recovery_plan(
            execution,
            &runtime,
            RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .unwrap();
    let checkpoint = plan.checkpoint.as_mut().unwrap();
    let foreign_target = checkpoint
        .branch_cells_for_test()
        .iter()
        .find(|cell| cell.branch_id == feature)
        .unwrap()
        .observation
        .target()
        .clone();
    let main = checkpoint
        .branch_cells_mut_for_test()
        .iter_mut()
        .find(|cell| cell.branch_id.0 == "main")
        .unwrap();
    replace_checkpoint_target(main, foreign_target);

    let recovered_medium = OwnedTestDurableMedium::new();
    let mut recovered = durable_runtime_for_medium(&recovered_medium);
    let error = recovered
        .durability_recovery()
        .recover(execution, plan)
        .unwrap_err();
    let error = crate::tests::support::expect_durability_failure(error);

    assert_eq!(error.class, RecoveryFailureClass::CorruptCheckpoint);
    assert!(error.detail.contains("foreign branch stream"));
    assert_eq!(recovered.history().immutable_commit_count(), 0);
}

#[test]
fn checkpoint_rejects_an_older_source_commit_outside_the_fork_points_first_parent_chain() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let medium = OwnedTestDurableMedium::new();
    let runtime = durable_runtime_for_medium(&medium);
    let services = runtime.owner_component_services();
    let main = runtime.main_branch_identity();
    let main_basis = || services.basis_port().admit_branch_basis(&main).unwrap();

    create_entity_outcome(execution, &runtime, "shared-ancestor");
    let ancestor = main_basis();
    create_entity_outcome(execution, &runtime, "abandoned-edit");
    let abandoned = main_basis();
    let archive = create_branch_from_main(&runtime, "keep-abandoned-root");
    services
        .lifecycle_port()
        .navigate_branch(execution, &abandoned, &ancestor)
        .unwrap();
    create_entity_outcome(execution, &runtime, "new-main-edit");
    let feature = create_branch_from_main(&runtime, "feature");
    create_entity_outcome_on_branch(execution, &runtime, "feature-edit", feature.clone());

    capture_and_file_checkpoint(execution, &runtime, &medium);
    let mut plan = medium
        .recovery_plan(
            execution,
            &runtime,
            RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .unwrap();
    let checkpoint = plan.checkpoint.as_mut().unwrap();
    let off_chain = checkpoint
        .branch_cells_for_test()
        .iter()
        .find(|cell| cell.branch_id == archive)
        .unwrap()
        .observation
        .target()
        .clone();
    let feature = checkpoint
        .branch_cells_mut_for_test()
        .iter_mut()
        .find(|cell| cell.branch_id == feature)
        .unwrap();
    replace_checkpoint_target(feature, off_chain);

    let recovered_medium = OwnedTestDurableMedium::new();
    let mut recovered = durable_runtime_for_medium(&recovered_medium);
    let error = recovered
        .durability_recovery()
        .recover(execution, plan)
        .unwrap_err();
    let error = crate::tests::support::expect_durability_failure(error);

    assert_eq!(error.class, RecoveryFailureClass::CorruptCheckpoint);
    assert!(error.detail.contains("foreign branch stream"), "{error:?}");
    assert_eq!(recovered.history().immutable_commit_count(), 0);
}

#[test]
fn tail_recovery_rejects_foreign_branch_target_substitution() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let medium = OwnedTestDurableMedium::new();
    let runtime = durable_runtime_for_medium(&medium);
    create_entity_outcome(execution, &runtime, "tail-lineage-seed");
    let feature = create_branch_from_main(&runtime, "feature");
    create_entity_outcome_on_branch(
        execution,
        &runtime,
        "feature-before-checkpoint",
        feature.clone(),
    );
    capture_and_file_checkpoint(execution, &runtime, &medium);
    let tail_commit = create_entity_outcome(execution, &runtime, "main-tail");
    let mut plan = medium
        .recovery_plan(
            execution,
            &runtime,
            RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .unwrap();
    let foreign_target = plan
        .checkpoint
        .as_ref()
        .unwrap()
        .branch_cells_for_test()
        .iter()
        .find(|cell| cell.branch_id == feature)
        .unwrap()
        .observation
        .target()
        .clone();
    let tail_cell = (*plan
        .tail_log_mut_for_test()
        .iter_mut()
        .map(|commit| commit.readmitted_envelope_mut_for_test(execution))
        .find(|envelope| envelope.commit.commit_id == tail_commit.commit.commit_id)
        .unwrap()
        .owner_branch_cell_checkpoint_mut())
    .as_mut()
    .unwrap();
    replace_checkpoint_target(tail_cell, foreign_target);

    let recovered_medium = OwnedTestDurableMedium::new();
    let mut recovered = durable_runtime_for_medium(&recovered_medium);
    let error = recovered
        .durability_recovery()
        .recover(execution, plan)
        .unwrap_err();
    let error = crate::tests::support::expect_durability_failure(error);

    assert_eq!(error.class, RecoveryFailureClass::CorruptCheckpoint);
    assert!(error.detail.contains("foreign branch stream"));
    assert_eq!(recovered.history().immutable_commit_count(), 0);
}

fn replace_checkpoint_target(
    checkpoint: &mut crate::branch::RelationalBranchCellCheckpoint,
    target: worth_foundational::FoundationalBranchTarget<crate::branch::RelationalBranchTarget>,
) {
    // The substitute is moved into the image's own runtime frame: a live
    // checkpoint cell and a canonical envelope's cell record different frames.
    let target = match target {
        worth_foundational::FoundationalBranchTarget::Basis(target) => {
            worth_foundational::FoundationalBranchTarget::basis(
                target.rebind_runtime_instance_id(checkpoint.runtime_instance_id),
            )
        }
        empty => empty,
    };
    checkpoint.observation = crate::branch::relational_branch_observation(
        checkpoint.runtime_instance_id,
        &checkpoint.branch_id.0,
        target,
        checkpoint.observation.generation(),
    )
    .unwrap();
}
