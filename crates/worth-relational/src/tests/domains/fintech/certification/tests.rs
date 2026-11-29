use worth_harness::facade::{
    ArtifactSurface, WorkflowCertificationRunner, WorkflowRuntimeProfile, WorkflowState,
};

use super::adapter::RelationalFintechWorkflowCertificationAdapter;
use super::plans::{
    relational_fintech_analysis_baseline_plan, relational_fintech_intraday_risk_plan,
    relational_fintech_settlement_repair_plan,
};

fn development_profile() -> WorkflowRuntimeProfile {
    WorkflowRuntimeProfile::new("fintech-development")
}

#[test]
fn workflow_certification_runner_proves_relational_fintech_analysis_baseline() {
    let runner = WorkflowCertificationRunner::new(RelationalFintechWorkflowCertificationAdapter);
    let plan = relational_fintech_analysis_baseline_plan();
    let report = runner.certify(&plan, &development_profile()).unwrap();

    assert_eq!(report.session.state, WorkflowState::Completed);
    assert!(report.failure_bundle.is_none());
    assert!(report
        .session
        .session_data
        .named_snapshots
        .contains_key("baseline_snapshot"));
    assert!(report
        .session
        .session_data
        .named_reads
        .contains_key("analysis_correction_case"));
    assert!(report.session.artifacts.iter().any(|artifact| {
        artifact.surface == ArtifactSurface::Diagnostics
            && artifact.boundary == WorkflowState::Inspected
    }));
    assert!(report.session.artifacts.iter().any(|artifact| {
        artifact.surface == ArtifactSurface::PatchChangeSurface
            && artifact.boundary == WorkflowState::Inspected
    }));
    assert!(report.session.artifacts.iter().any(|artifact| {
        artifact.surface == ArtifactSurface::ComplexityCounters
            && artifact.boundary == WorkflowState::Inspected
    }));
    let budget = report
        .session
        .artifacts
        .iter()
        .find(|artifact| {
            artifact.surface == ArtifactSurface::BudgetOutcome
                && artifact.boundary == WorkflowState::Inspected
        })
        .unwrap();
    assert_eq!(
        budget.metadata.get("budget_all_passed").map(String::as_str),
        Some("true")
    );
}

#[test]
fn workflow_certification_runner_proves_relational_fintech_intraday_risk() {
    let runner = WorkflowCertificationRunner::new(RelationalFintechWorkflowCertificationAdapter);
    let plan = relational_fintech_intraday_risk_plan();
    let report = runner.certify(&plan, &development_profile()).unwrap();

    assert_eq!(report.session.state, WorkflowState::Completed);
    assert!(report.failure_bundle.is_none());
    assert!(report
        .session
        .session_data
        .named_reads
        .contains_key("analysis_intraday_case"));
    assert!(report
        .session
        .session_data
        .named_replays
        .contains_key("analysis_intraday_replay"));
    assert!(report
        .session
        .artifacts
        .iter()
        .any(|artifact| { artifact.surface == ArtifactSurface::ReplayRecoveryTruthState }));
}

#[test]
fn workflow_certification_runner_proves_relational_fintech_settlement_repair() {
    let runner = WorkflowCertificationRunner::new(RelationalFintechWorkflowCertificationAdapter);
    let plan = relational_fintech_settlement_repair_plan();
    let report = runner.certify(&plan, &development_profile()).unwrap();

    assert_eq!(report.session.state, WorkflowState::Completed);
    assert!(report.failure_bundle.is_none());
    assert!(report
        .session
        .session_data
        .named_reads
        .contains_key("analysis_repair_case"));
    assert!(report
        .session
        .session_data
        .named_replays
        .contains_key("analysis_repair_replay"));
    assert!(report
        .session
        .artifacts
        .iter()
        .any(|artifact| { artifact.surface == ArtifactSurface::ReplayRecoveryTruthState }));
}
