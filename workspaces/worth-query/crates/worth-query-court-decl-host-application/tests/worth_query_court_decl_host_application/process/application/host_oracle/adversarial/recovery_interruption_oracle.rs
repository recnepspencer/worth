//! Kill unified Store recovery and application opening at their process
//! boundaries. Reopen across committed, custody and pre-operation postures
//! and compare with the memory-only reference.
mod child;

pub(super) use self::child::kill_recovery_with_build_and_ctx;
use self::child::{kill_recovery, kill_recovery_role, measure_recovery_role};
use super::super::opening;
use super::oracle_verifier::{build_reference, verify_reopen_and_continue};
use super::recovery_fixtures::{
    discover_committed_wal_ordinal, prepare_committed_in_flight, prepare_pre_operation,
    prepare_unpublished_custody,
};
use crate::recovery_interruption::leave_staged_orphan;
use worth_execution::ExecutionRequest;
use worth_query_testkit_application_oracle::facade::host_observation::adversarial_verdict::RecoveredPrefix;
use worth_store::physical_runtime::{
    certification::MediaOperationRole, PhysicalRecoveryYieldpointStage as PhysStage,
};
use worth_store_application::{
    ApplicationHomeOpeningEdge as OpenEdge, ApplicationHomeOpeningStage as OpenStage,
};

// No wildcard: any new ApplicationHomeOpeningStage must extend this roster.
pub(super) const fn opening_stage_index(stage: OpenStage) -> usize {
    match stage {
        OpenStage::DescriptorIncarnation => 0,
        OpenStage::NativeReadmission => 1,
        OpenStage::WorldReconciliation => 2,
        OpenStage::QueryReadmission => 3,
        OpenStage::Custody => 4,
        OpenStage::ServiceHandoff => 5,
    }
}

#[test]
fn host_recovery_killed_at_every_physical_recovery_stage() {
    let req = opening::serial();
    let execution = ExecutionRequest::serial(&req);
    let reference = build_reference(&execution);
    let committed_ordinal = discover_committed_wal_ordinal(&execution);
    let committed = prepare_committed_in_flight(committed_ordinal, &execution);
    let custody = prepare_unpublished_custody(&execution);
    let pre_op = prepare_pre_operation(&execution);
    for stage in PhysStage::UNIFIED_OPEN {
        let spec = format!("phys:{}", stage.label());
        let ctx = format!("committed/{spec}");
        committed.restore();
        let orphan =
            (stage == PhysStage::OrphansRemoved).then(|| leave_staged_orphan(committed.location()));
        kill_recovery(committed.location(), &spec, &ctx);
        if let Some(orphan) = orphan {
            assert!(
                !orphan.exists(),
                "{ctx}: orphan must be removed before the kill"
            );
        }
        let verdict =
            verify_reopen_and_continue(committed.location(), &reference, &execution, &ctx);
        assert_eq!(verdict, RecoveredPrefix::CommittedInFlight, "{ctx}");
    }

    // Also prove physical recovery kills across UnpublishedCustody and PreOperation postures.
    for stage in [
        PhysStage::WalStaged,
        PhysStage::RootPublicationComplete,
        PhysStage::ServingHandoff,
    ] {
        let spec = format!("phys:{}", stage.label());
        let custody_ctx = format!("custody/{spec}");
        custody.restore();
        kill_recovery(custody.location(), &spec, &custody_ctx);
        let v =
            verify_reopen_and_continue(custody.location(), &reference, &execution, &custody_ctx);
        assert!(
            matches!(v, RecoveredPrefix::UnpublishedCustody { .. }),
            "{custody_ctx}: {v:?}"
        );
        let preop_ctx = format!("preop/{spec}");
        pre_op.restore();
        kill_recovery(pre_op.location(), &spec, &preop_ctx);
        let v = verify_reopen_and_continue(pre_op.location(), &reference, &execution, &preop_ctx);
        assert_eq!(v, RecoveredPrefix::PreOperation, "{preop_ctx}");
    }
}

#[test]
fn host_recovery_killed_at_every_opening_stage_before_and_after() {
    let req = opening::serial();
    let execution = ExecutionRequest::serial(&req);
    let reference = build_reference(&execution);
    let committed_ordinal = discover_committed_wal_ordinal(&execution);
    let postures = [
        (
            "committed",
            prepare_committed_in_flight(committed_ordinal, &execution),
        ),
        ("custody", prepare_unpublished_custody(&execution)),
        ("preop", prepare_pre_operation(&execution)),
    ];
    for stage in OpenStage::ALL {
        assert_eq!(OpenStage::ALL[opening_stage_index(stage)], stage);
    }
    for (posture, fixture) in &postures {
        for stage in OpenStage::ALL {
            for edge in [OpenEdge::Before, OpenEdge::After] {
                fixture.restore();
                let edge_tag = if edge == OpenEdge::Before {
                    "before"
                } else {
                    "after"
                };
                let spec = format!("open:{}:{edge_tag}", opening_stage_index(stage));
                let label = format!("{posture}/{stage:?}:{edge:?}");
                kill_recovery(fixture.location(), &spec, &label);
                let v =
                    verify_reopen_and_continue(fixture.location(), &reference, &execution, &label);
                assert_expected_posture(posture, &v, &label);
            }
        }
    }
}

#[test]
fn host_recovery_killed_at_every_recovery_sync_barrier_and_chained_kills() {
    let req = opening::serial();
    let execution = ExecutionRequest::serial(&req);
    let reference = build_reference(&execution);
    let committed_ordinal = discover_committed_wal_ordinal(&execution);
    let committed = prepare_committed_in_flight(committed_ordinal, &execution);
    let custody = prepare_unpublished_custody(&execution);
    let pre_op = prepare_pre_operation(&execution);

    // Only count physical recovery barriers here. Opening-stage kills are
    // covered by the Home opening observer.
    for (posture, fixture) in [
        ("committed", &committed),
        ("custody", &custody),
        ("preop", &pre_op),
    ] {
        for (role_tag, role) in [
            ("replace", MediaOperationRole::AtomicReplace),
            (
                "dir_sync",
                MediaOperationRole::SynchronizeDirectoryPublication,
            ),
            ("sync", MediaOperationRole::SynchronizeFileState),
        ] {
            let (count, _) = measure_recovery_role(fixture, role_tag, posture);
            let (repeated, _) = measure_recovery_role(fixture, role_tag, posture);
            assert_eq!(
                count, repeated,
                "{posture}/{role_tag}: physical barrier count"
            );
            if posture == "committed" {
                assert!(count > 0, "committed WAL replay must reach {role_tag}");
            }
            for ordinal in 1..=count {
                kill_recovery_role(fixture, (role_tag, role), (ordinal, count), posture);
                let label = format!("{posture}/recovery_{role_tag}#{ordinal}_of_{count}");
                let verdict =
                    verify_reopen_and_continue(fixture.location(), &reference, &execution, &label);
                assert_expected_posture(posture, &verdict, &label);
            }
        }
    }

    let chain = [
        format!("phys:{}", PhysStage::WalStaged.label()),
        format!(
            "open:{}:after",
            opening_stage_index(OpenStage::WorldReconciliation)
        ),
        format!("open:{}:after", opening_stage_index(OpenStage::Custody)),
    ];
    for (posture, fixture) in [
        ("committed", &committed),
        ("custody", &custody),
        ("preop", &pre_op),
    ] {
        fixture.restore();
        for spec in &chain {
            kill_recovery(
                fixture.location(),
                spec,
                &format!("chained/{posture}/{spec}"),
            );
        }
        let label = format!("chained/{posture}");
        let v = verify_reopen_and_continue(fixture.location(), &reference, &execution, &label);
        assert_expected_posture(posture, &v, &label);
    }
}

fn assert_expected_posture(posture: &str, verdict: &RecoveredPrefix, label: &str) {
    match posture {
        "committed" => assert_eq!(*verdict, RecoveredPrefix::CommittedInFlight, "{label}"),
        "custody" => assert!(
            matches!(verdict, RecoveredPrefix::UnpublishedCustody { .. }),
            "{label}: {verdict:?}"
        ),
        "preop" => assert_eq!(*verdict, RecoveredPrefix::PreOperation, "{label}"),
        other => panic!("unknown posture {other}"),
    }
}
