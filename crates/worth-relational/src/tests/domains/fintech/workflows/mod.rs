use crate::facade::history::BranchId;
use crate::tests::support::{changed_entities, field_key, read_entity_field};

mod persistence;

use super::actions::{
    build_branch_scoped_case_index, capture_world_snapshot, checkpoint_world,
    commit_case_trade_after_savepoint, correct_seeded_trade_candidate,
    diverge_case_trade_on_branch, emit_trade_correction_audit_record, open_analysis_branch,
    open_audit_branch, recover_checkpointed_world, refresh_risk_views, register_case_book_index,
    release_snapshot_handle, repair_seeded_failed_settlement, shock_market_on_branch,
    stress_seeded_intraday_risk,
};
use super::comparisons::{compare_case_truth, compare_replay_probe};
use super::complexity::{
    assert_counter_at_most, contract_ids, measure_world_action, workflow_budgets, ComplexityBudget,
};
use super::failure_injection::{
    damage_filed_checkpoint, drop_latest_parent_envelope_for_replay,
    invalid_savepoint_rollback_code, replay_latest_commit_on_wrong_branch,
    rollback_seeded_trade_correction_after_savepoint,
};
use super::fixture::FintechWorld;
use super::invariants::{
    assert_correction_case_transition, assert_fixture_shape, assert_intraday_risk_case_transition,
    assert_observability_overlap_stable, assert_observability_surfaces_agree,
    assert_recovery_matches_truth, assert_replay_targets_branch,
    assert_settlement_repair_case_transition, assert_snapshot_release_contract,
};
use super::probes::{
    capture_case_truth_probe, capture_observability_probe, capture_recovery_probe,
    capture_replay_probe, read_snapshot_probe, read_version_probe, ProbeStage,
};
use super::scales::FintechScale;
use super::scenarios::{setup_world_for, FintechScenario};

pub(super) fn setup_smoke_world(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> FintechWorld {
    let world = setup_world_for(execution, FintechScenario::SmokeBook);
    assert_fixture_shape(&world, FintechScale::smoke());
    world
}

#[test]
fn fintech_snapshot_release_preserves_historical_visibility_and_invalidates_handle_reads() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let mut world = setup_world_for(execution, FintechScenario::HistoricalVisibility);
    let analysis = open_analysis_branch(execution, &mut world);
    let baseline_snapshot = capture_world_snapshot(&mut world);
    let baseline_probe = read_snapshot_probe(
        execution,
        &world,
        super::fixture::FintechCaseRole::LateTradeCorrection,
        &baseline_snapshot,
        ProbeStage::Baseline,
    );

    let _correction = correct_seeded_trade_candidate(execution, &mut world, analysis.clone());
    let _audit = emit_trade_correction_audit_record(execution, &mut world, analysis);

    let historical_after_mutation = read_snapshot_probe(
        execution,
        &world,
        super::fixture::FintechCaseRole::LateTradeCorrection,
        &baseline_snapshot,
        ProbeStage::PostMutation,
    );
    let historical_after_release = {
        let version_id = baseline_snapshot.version_id();
        assert!(release_snapshot_handle(&mut world, &baseline_snapshot));
        assert!(world
            .runtime
            .read_truth()
            .read_snapshot(&baseline_snapshot, execution)
            .expect("read request remains live")
            .is_none());
        read_version_probe(
            execution,
            &world,
            super::fixture::FintechCaseRole::LateTradeCorrection,
            version_id,
            ProbeStage::PostRecovery,
        )
    };

    assert_snapshot_release_contract(
        &baseline_probe,
        &historical_after_mutation,
        &historical_after_release,
    );
}

#[test]
fn fintech_analysis_workflow_preserves_branching_snapshots_and_trade_correction() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let mut world = setup_smoke_world(execution);
    let analysis = open_analysis_branch(execution, &mut world);
    let baseline_snapshot = world
        .runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let baseline_probe = read_snapshot_probe(
        execution,
        &world,
        super::fixture::FintechCaseRole::LateTradeCorrection,
        &baseline_snapshot,
        ProbeStage::Baseline,
    );
    let baseline_observability = capture_observability_probe(&world, ProbeStage::Baseline);

    let _shock = shock_market_on_branch(execution, &mut world, analysis.clone());
    let _correction = correct_seeded_trade_candidate(execution, &mut world, analysis.clone());
    let _audit = emit_trade_correction_audit_record(execution, &mut world, analysis.clone());
    let _risk = refresh_risk_views(execution, &mut world, analysis.clone());

    let main_read = world
        .runtime
        .read_truth()
        .read_snapshot(&baseline_snapshot, execution)
        .expect("read request remains live")
        .unwrap();
    let analysis_read = world.read_latest(execution);
    assert_ne!(main_read.entities().len(), 0);
    assert!(analysis_read
        .entities()
        .iter()
        .any(|entity| read_entity_field(entity, field_key("corrected")) == Some("true".into())));
    assert_eq!(
        world
            .runtime
            .history()
            .branch_head(&BranchId("analysis".to_string())),
        world.runtime.history().latest_commit()
    );
    let post_probe = capture_case_truth_probe(
        execution,
        &world,
        super::fixture::FintechCaseRole::LateTradeCorrection,
        ProbeStage::PostMutation,
    );
    let post_observability = capture_observability_probe(&world, ProbeStage::PostMutation);
    assert_correction_case_transition(&baseline_probe, &post_probe);
    assert_observability_overlap_stable(&baseline_observability, &post_observability);
}

#[test]
fn fintech_intraday_risk_workflow_exposes_open_breach_on_analysis_branch() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let mut world = setup_smoke_world(execution);
    let analysis = open_analysis_branch(execution, &mut world);
    let baseline_probe = capture_case_truth_probe(
        execution,
        &world,
        super::fixture::FintechCaseRole::IntradayRisk,
        ProbeStage::Baseline,
    );

    let _stress = stress_seeded_intraday_risk(execution, &mut world, analysis.clone());
    let post_probe = capture_case_truth_probe(
        execution,
        &world,
        super::fixture::FintechCaseRole::IntradayRisk,
        ProbeStage::PostMutation,
    );
    let analysis_read = world.read_latest(execution);
    let replay_probe = capture_replay_probe(execution, &mut world, analysis.clone());
    let post_replay_probe = capture_case_truth_probe(
        execution,
        &world,
        super::fixture::FintechCaseRole::IntradayRisk,
        ProbeStage::PostReplay,
    );

    assert!(analysis_read.entities().iter().any(|entity| {
        read_entity_field(entity, field_key("entity_type")) == Some("limit_breach".into())
            && read_entity_field(entity, field_key("status")) == Some("open".into())
    }));
    assert_eq!(
        world
            .runtime
            .history()
            .branch_head(&BranchId("analysis".to_string())),
        world.runtime.history().latest_commit()
    );
    assert_intraday_risk_case_transition(&baseline_probe, &post_probe);
    assert!(compare_case_truth(&post_probe, &post_replay_probe).is_empty());
    assert!(compare_replay_probe(&replay_probe, &replay_probe).is_empty());
    assert_replay_targets_branch(&replay_probe, &analysis);
}

#[test]
fn fintech_settlement_repair_workflow_exposes_repaired_settlement_on_analysis_branch() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let mut world = setup_smoke_world(execution);
    let analysis = open_analysis_branch(execution, &mut world);
    let baseline_probe = capture_case_truth_probe(
        execution,
        &world,
        super::fixture::FintechCaseRole::FailedSettlementRepair,
        ProbeStage::Baseline,
    );

    let _repair = repair_seeded_failed_settlement(execution, &mut world, analysis.clone());
    let post_probe = capture_case_truth_probe(
        execution,
        &world,
        super::fixture::FintechCaseRole::FailedSettlementRepair,
        ProbeStage::PostMutation,
    );
    let analysis_read = world.read_latest(execution);

    assert!(analysis_read.entities().iter().any(|entity| {
        read_entity_field(entity, field_key("entity_type")) == Some("settlement".into())
            && read_entity_field(entity, field_key("status")) == Some("repaired".into())
    }));
    assert_eq!(
        world
            .runtime
            .history()
            .branch_head(&BranchId("analysis".to_string())),
        world.runtime.history().latest_commit()
    );
    assert_settlement_repair_case_transition(&baseline_probe, &post_probe);
}
