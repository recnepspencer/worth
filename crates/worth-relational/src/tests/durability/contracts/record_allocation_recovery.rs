//! Record-allocation recovery courts: reused slot consumption, burned append
//! frontier, orphaned append reservation and orphaned reclaimed reservation.
//! Fixture adaptation (C2.4): restored from df2420390e / f9f15bf8c8 on the
//! Memory runtime (Embedded checkpoint plus tail recovery plan), since these
//! claims exercise record-identity allocator frontiers and tail replay without
//! physical-medium content.
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyFieldsPort as _;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyOwnerPort as _;
use worth_relational_durability::internal_port::durability::data::recovery_plan::RecoveryPlanFieldsFixturePort as _;
use worth_relational_durability::internal_port::durability::migration::readmitted_canonical_commit::ReadmittedCanonicalCommitOwnerPort as _;
use worth_relational_storage::internal_port::runtime::state::subsystems::record_identity::recovery::RecordIdentitySubsystemFixturePort as _;
use super::*;
use crate::facade::config::RelationalRuntimeProfile;
use crate::durability::data::RecoveryVerificationMode as RecoveryMode;

#[test]
fn tail_replay_consumes_canonical_reused_record_allocation() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let runtime = runtime_with_test_schema_profile(RelationalRuntimeProfile::AiWorkflow);
    let created = create_entity_outcome(execution, &runtime, "allocation-before");
    let original = changed_entities(&created)[0];
    assert!(runtime
        .visibility_authority()
        .release_snapshot(&created.snapshot)
        .is_ok());
    let deleted = delete_entity(execution, &runtime, original);
    assert!(runtime
        .visibility_authority()
        .release_snapshot(&deleted.snapshot)
        .is_ok());
    assert!(
        runtime
            .retention()
            .run_pass(execution)
            .unwrap()
            .entity_reclaimed
            <= 1
    );
    assert_eq!(
        runtime
            .storage_access()
            .storage_stats(execution)
            .unwrap()
            .reusable_entity_slots,
        1
    );
    runtime
        .durability_authority()
        .checkpoint(execution)
        .unwrap();
    let replacement = create_entity(execution, &runtime, "allocation-after");
    let plan = runtime
        .durability()
        .recovery_plan(execution, RecoveryMode::NormalRecoveryVerification)
        .unwrap();
    let mut recovered = runtime_with_test_schema_profile(RelationalRuntimeProfile::AiWorkflow);
    recovered
        .durability_recovery()
        .recover(execution, plan)
        .unwrap();
    assert_eq!(replacement.local_slot, original.local_slot);
    assert!(replacement.generation.0 > original.generation.0);
    let current = recovered
        .read_truth()
        .read_version(execution, recovered.current_version_id())
        .expect("read request remains live");
    assert_eq!(
        read_entity_name(current.get_entity(replacement).unwrap()),
        Some("allocation-after".into())
    );
    let historical = recovered
        .read_truth()
        .read_version(execution, created.version_id)
        .expect("read request remains live");
    assert_eq!(
        read_entity_name(historical.get_entity(original).unwrap()),
        Some("allocation-before".into())
    );
}

#[test]
fn checkpoint_restores_burned_append_frontier_beyond_all_retained_roots() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    let original = create_entity(execution, &runtime, "frontier-root");
    let mut burned = runtime.record_identity.begin_allocations();
    let reservation = burned
        .reserve(
            crate::history::data::RecordAllocationClass::Entity,
            original.partition_id,
        )
        .unwrap();
    assert_eq!(reservation.slot as u64, original.local_slot.0 + 1);
    drop(burned);
    runtime
        .durability_authority()
        .checkpoint(execution)
        .unwrap();

    let plan = runtime
        .durability()
        .recovery_plan(execution, RecoveryMode::NormalRecoveryVerification)
        .unwrap();
    let mut recovered = runtime_with_test_schema();
    recovered
        .durability_recovery()
        .recover(execution, plan)
        .unwrap();
    let after_recovery = create_entity(execution, &recovered, "frontier-after-recovery");

    assert_eq!(after_recovery.local_slot.0, original.local_slot.0 + 2);
    assert_eq!(after_recovery.generation.0, 1);
}

#[test]
fn recovery_releases_orphaned_append_reservation_without_reusing_its_gap() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    let original = create_entity(execution, &runtime, "orphan-append-root");
    let mut pending = runtime.record_identity.begin_allocations();
    let reservation = pending
        .reserve(
            crate::history::data::RecordAllocationClass::Entity,
            original.partition_id,
        )
        .unwrap();
    assert_eq!(reservation.slot as u64, original.local_slot.0 + 1);
    runtime
        .durability_authority()
        .checkpoint(execution)
        .unwrap();
    let plan = runtime
        .durability()
        .recovery_plan(execution, RecoveryMode::NormalRecoveryVerification)
        .unwrap();
    drop(pending);

    let mut recovered = runtime_with_test_schema();
    recovered
        .durability_recovery()
        .recover(execution, plan)
        .unwrap();

    assert!(recovered
        .record_identity
        .pending_snapshot_for_test()
        .is_empty());
    let after_recovery = create_entity(execution, &recovered, "orphan-append-after");
    assert_eq!(after_recovery.local_slot.0, original.local_slot.0 + 2);
}

#[test]
fn recovery_returns_orphaned_reclaimed_reservation_to_reuse() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema_profile(RelationalRuntimeProfile::AiWorkflow);
    let created = create_entity_outcome(execution, &runtime, "orphan-reclaimed-root");
    let original = changed_entities(&created)[0];
    assert!(runtime
        .visibility_authority()
        .release_snapshot(&created.snapshot)
        .is_ok());
    let deleted = delete_entity(execution, &runtime, original);
    assert!(runtime
        .visibility_authority()
        .release_snapshot(&deleted.snapshot)
        .is_ok());
    runtime.retention().run_pass(execution).unwrap();
    let mut pending = runtime.record_identity.begin_allocations();
    let reservation = pending
        .reserve(
            crate::history::data::RecordAllocationClass::Entity,
            original.partition_id,
        )
        .unwrap();
    assert_eq!(reservation.slot as u64, original.local_slot.0);
    runtime
        .durability_authority()
        .checkpoint(execution)
        .unwrap();
    let plan = runtime
        .durability()
        .recovery_plan(execution, RecoveryMode::NormalRecoveryVerification)
        .unwrap();
    drop(pending);

    let mut recovered = runtime_with_test_schema_profile(RelationalRuntimeProfile::AiWorkflow);
    recovered
        .durability_recovery()
        .recover(execution, plan)
        .unwrap();

    assert!(recovered
        .record_identity
        .pending_snapshot_for_test()
        .is_empty());
    let replacement = create_entity(execution, &recovered, "orphan-reclaimed-after");
    assert_eq!(replacement.local_slot, original.local_slot);
    assert!(replacement.generation.0 > original.generation.0);
}

#[test]
fn tail_replay_rejects_canonical_allocation_targeting_a_live_slot() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let medium = OwnedTestDurableMedium::new();
    let runtime = durable_runtime_for_medium(&medium);
    let original = create_entity(execution, &runtime, "allocation-live");
    capture_and_file_checkpoint(execution, &runtime, &medium);
    create_entity(execution, &runtime, "allocation-tail");
    let mut plan = medium
        .recovery_plan(
            execution,
            &runtime,
            RecoveryMode::NormalRecoveryVerification,
        )
        .unwrap();
    let tail = plan
        .tail_log_mut_for_test()
        .last_mut()
        .expect("tail commit is selected")
        .readmitted_envelope_mut_for_test(execution);
    let forged = crate::identity::data::EntityId::new(
        original.partition_id,
        original.local_slot.0,
        original.generation.0.saturating_add(1),
    );
    tail.install_record_allocations(vec![
        crate::history::data::CanonicalRecordAllocation::with_origin(
            0,
            crate::transactions::data::RecordRef::Entity(forged),
            crate::history::data::RecordAllocationOrigin::Reclaimed {
                prior_generation: original.generation.0,
            },
        ),
    ]);

    let mut recovered = durable_runtime_for_medium(&medium);
    let error = recovered
        .durability_recovery()
        .recover(execution, plan)
        .expect_err("replay must not overwrite a live checkpoint slot");
    let error = crate::tests::support::expect_durability_failure(error);

    assert_eq!(error.class, RecoveryFailureClass::ReplayFailure);
    assert!(error.detail.contains("selects unavailable Entity"));
    assert_eq!(recovered.history().immutable_commit_count(), 0);
}

#[test]
fn tail_replay_rejects_missing_canonical_allocation_evidence() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let medium = OwnedTestDurableMedium::new();
    let runtime = durable_runtime_for_medium(&medium);
    create_entity(execution, &runtime, "allocation-checkpoint");
    capture_and_file_checkpoint(execution, &runtime, &medium);
    create_entity(execution, &runtime, "allocation-tail");
    let mut plan = medium
        .recovery_plan(
            execution,
            &runtime,
            RecoveryMode::NormalRecoveryVerification,
        )
        .unwrap();
    plan.tail_log_mut_for_test()
        .last_mut()
        .expect("tail commit is selected")
        .readmitted_envelope_mut_for_test(execution)
        .install_record_allocations(Vec::new());

    let mut recovered = durable_runtime_for_medium(&medium);
    let error = recovered
        .durability_recovery()
        .recover(execution, plan)
        .expect_err("replay must require canonical allocation evidence");
    let error = crate::tests::support::expect_durability_failure(error);

    assert_eq!(error.class, RecoveryFailureClass::ReplayFailure);
    assert!(error.detail.contains("missing ordinal 0"));
    assert_eq!(recovered.history().immutable_commit_count(), 0);
}

#[test]
fn tail_replay_gap_admission_cannot_replace_a_different_canonical_effect() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let medium = OwnedTestDurableMedium::new();
    let runtime = durable_runtime_for_medium(&medium);
    let checkpoint_entity = create_entity(execution, &runtime, "allocation-gap-checkpoint");
    capture_and_file_checkpoint(execution, &runtime, &medium);
    let tail_entity = create_entity(execution, &runtime, "allocation-gap-tail");
    let mut plan = medium
        .recovery_plan(
            execution,
            &runtime,
            RecoveryMode::NormalRecoveryVerification,
        )
        .unwrap();
    let forged_entity = crate::identity::data::EntityId::new(
        tail_entity.partition_id,
        checkpoint_entity.local_slot.0 + 4,
        tail_entity.generation.0,
    );
    plan.tail_log_mut_for_test()
        .last_mut()
        .expect("tail commit")
        .readmitted_envelope_mut_for_test(execution)
        .install_record_allocations(vec![
            crate::history::data::CanonicalRecordAllocation::with_origin(
                0,
                crate::transactions::data::RecordRef::Entity(forged_entity),
                crate::history::data::RecordAllocationOrigin::AppendFrontier,
            ),
        ]);

    let mut recovered = durable_runtime_for_medium(&medium);
    let error = recovered
        .durability_recovery()
        .recover(execution, plan)
        .expect_err("gap admission cannot authorize a different replayed effect");
    let error = crate::tests::support::expect_durability_failure(error);

    assert_eq!(error.class, RecoveryFailureClass::ReplayFailure);
    assert!(error.detail.contains("canonical effect"));
    assert_eq!(recovered.history().immutable_commit_count(), 0);
}

/// Recovers [`owned_birth_tail`] after `tamper` edits its durable Birth (#393).
fn replay_owned_birth(
    tamper: fn(&mut crate::history::data::CanonicalCommitEnvelopeBody),
) -> Result<(), String> {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);
    let (runtime, birth, mut recovered) = owned_birth_tail(execution);
    let mut plan = runtime
        .durability()
        .recovery_plan(execution, RecoveryMode::NormalRecoveryVerification)
        .unwrap();
    let mut tail = plan.tail_log_mut_for_test().iter_mut();
    let entry = tail.find(|entry| entry.envelope().commit.commit_id == birth);
    tamper(entry.unwrap().readmitted_envelope_mut_for_test(execution));
    let recovery = recovered.durability_recovery().recover(execution, plan);
    recovery.map(drop).map_err(|stop| format!("{stop:?}"))
}

#[test]
fn tail_replay_derives_owned_publication_allocations_from_the_recorded_publication() {
    replay_owned_birth(|_| {}).expect("the recorded publication accounts for every allocation");
}

#[test]
fn tail_replay_refuses_ownership_evidence_its_recorded_publication_does_not_derive() {
    use crate::history::data::CanonicalRecordAllocation as Allocation;
    use crate::{identity::data::RelationId, transactions::data::RecordRef};
    type Body = crate::history::data::CanonicalCommitEnvelopeBody;
    let without_publication: fn(&mut Body) = |body| *body.owner_required_output_origin_mut() = None;
    let recorded_unowned: fn(&mut Body) = |body| {
        let origin = body.owner_required_output_origin().as_deref().unwrap();
        let mut origin: crate::history::data::CanonicalRequiredOutputOrigin =
            rmp_serde::from_slice(&rmp_serde::to_vec(origin).unwrap()).unwrap();
        origin.source_scope_owned = false;
        *body.owner_required_output_origin_mut() = Some(std::sync::Arc::new(origin));
    };
    // Well-formed evidence for the next slot of the last allocated block.
    let extra_allocation: fn(&mut Body) = |body| {
        let mut allocations = body.record_allocations().to_vec();
        let last = allocations.last().unwrap().clone();
        let RecordRef::Relation(id) = *last.record() else {
            panic!("ownership completion allocates relations last")
        };
        let slot = id.local_slot_value() + 1;
        let next = RecordRef::Relation(RelationId::new(
            id.partition_id,
            slot,
            id.generation_value(),
        ));
        allocations.push(Allocation::with_origin(
            last.ordinal() + 1,
            next,
            last.origin(),
        ));
        body.install_record_allocations(allocations);
    };
    let tampers = [(7, without_publication), (7, recorded_unowned)];
    for (remaining, tamper) in tampers.into_iter().chain([(1, extra_allocation)]) {
        let refusal = replay_owned_birth(tamper).expect_err("unaccounted evidence refuses replay");
        let expected = format!("ReplayEvidenceRemaining {{ remaining: {remaining} }}");
        assert!(refusal.contains(&expected), "{refusal}");
    }
}
