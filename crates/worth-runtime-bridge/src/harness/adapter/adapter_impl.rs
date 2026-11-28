use std::collections::{BTreeMap, BTreeSet};

use worth_harness::facade::{
    run_id, AdapterSupport, CaptureDepth, DiagnosticsLevel, ExecutionMode, ExecutionProfile,
    ExecutionRequest, HarnessAdapter, HarnessCapabilities, MutationBatch, ObservationStatus,
    RecordSchemaVersion, RunOutcome, RunRecord, RunStatus, ScenarioFixture, SnapshotRecord,
    TargetStatusRecord,
};

use crate::facade::{
    BridgeDeliveryIntent, BridgeHistoricalEvaluationExplanation, BridgeReplayMode,
    BridgeRouteRequest, BridgeTruthViewSelector, HistoricalEvaluationDeclaration,
    RuntimeBridgeBuilder, SnapshotReadPacket, TruthBranchIdentity, TruthCommitIdentity,
};
use crate::source::BridgeSourceCapabilitySet;

use super::super::fixtures::BridgeHarnessFixture;
use super::target_id::BridgeHarnessTargetId;
use super::types::{
    BridgeHarnessAdapter, BridgeHarnessError, BridgeHarnessSession, PolicyBuilderLoadOrder,
    SourceAdapterBehavior, SourceAdapterShape, SourceBuilderLoadOrder,
};

impl HarnessAdapter for BridgeHarnessAdapter {
    type Runtime = BridgeHarnessSession;
    type Fixture = BridgeHarnessFixture;
    type Mutation = std::convert::Infallible;
    type TargetId = BridgeHarnessTargetId;
    type Error = BridgeHarnessError;

    fn adapter_name(&self) -> &'static str {
        "worth-runtime-bridge"
    }

    fn capabilities(&self) -> HarnessCapabilities {
        let mut capabilities = HarnessCapabilities::default();
        capabilities.execution_modes =
            BTreeSet::from([ExecutionMode::RuntimeDefault, ExecutionMode::Serial]);
        capabilities.diagnostics_levels = BTreeSet::from([
            DiagnosticsLevel::Operational,
            DiagnosticsLevel::Development,
            DiagnosticsLevel::Forensic,
        ]);
        capabilities.capture_depths = BTreeSet::from([
            CaptureDepth::Minimal,
            CaptureDepth::Standard,
            CaptureDepth::Rich,
        ]);
        capabilities.replay_support = AdapterSupport::Supported;
        capabilities.rich_record_kinds = BTreeSet::from([
            "bridge_route_record".to_string(),
            "bridge_delivery_receipt".to_string(),
            "bridge_historical_evaluation_record".to_string(),
        ]);
        capabilities
    }

    fn create_runtime(&self) -> Result<Self::Runtime, Self::Error> {
        Ok(BridgeHarnessSession::default())
    }

    fn prepare_runtime(
        &self,
        runtime: &mut Self::Runtime,
        profile: &ExecutionProfile,
    ) -> Result<(), Self::Error> {
        runtime_loading::prepare_runtime_profile(runtime, profile)
    }

    fn load_fixture(
        &self,
        runtime: &mut Self::Runtime,
        fixture: &ScenarioFixture<Self::Fixture>,
    ) -> Result<(), Self::Error> {
        runtime_loading::load_bridge_fixture(runtime, fixture)
    }

    fn apply_mutation_batch(
        &self,
        _runtime: &mut Self::Runtime,
        _batch: &MutationBatch<Self::Mutation>,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn execute(
        &self,
        runtime: &mut Self::Runtime,
        fixture: &ScenarioFixture<Self::Fixture>,
        request: &ExecutionRequest<Self::TargetId>,
        profile: &ExecutionProfile,
    ) -> Result<RunRecord<Self::TargetId>, Self::Error> {
        crate::host_execution::with_declared_request(
            fixture.fixture.policy().execution(),
            |resource_request| {
                let runtime_bridge = runtime
                    .runtime
                    .as_ref()
                    .ok_or_else(|| BridgeHarnessError::new("bridge runtime not loaded"))?;
                let target = request.targets.first().ok_or_else(|| {
                    BridgeHarnessError::new("bridge execution requires one target")
                })?;
                let harness_target = harness_target_from_id(target)?;
                let scenario_id_value = worth_harness::facade::scenario_id(&fixture.name);
                let run_id_value = run_id(&scenario_id_value, &profile.name, &request.name);

                let execution = match harness_target {
                    HarnessTarget::CommittedRoute { commit_identity } => {
                        let route = runtime_bridge
                            .plan_committed_patch(
                                BridgeRouteRequest::for_commit(commit_identity),
                                resource_request,
                            )
                            .map_err(|error| {
                                BridgeHarnessError::new(format!("bridge planning failed: {error}"))
                            })?;
                        let result = runtime_bridge
                            .deliver_invalidation(route, resource_request)
                            .map_err(|error| {
                                BridgeHarnessError::new(format!("bridge delivery failed: {error}"))
                            })?;
                        HarnessExecution::Route { result }
                    }
                    HarnessTarget::HistoricalCommit {
                        branch_identity,
                        commit_identity,
                    } => execute_historical_request(
                        runtime_bridge,
                        HistoricalEvaluationDeclaration::new(
                            BridgeTruthViewSelector::historical_commit(
                                branch_identity,
                                commit_identity,
                            ),
                            BridgeReplayMode::Enabled,
                            fixture.fixture.policy().diagnostics_tier(),
                            BridgeDeliveryIntent::PrepareSignalEvaluation,
                        ),
                        resource_request,
                    )?,
                    HarnessTarget::BranchHead { branch_identity } => execute_historical_request(
                        runtime_bridge,
                        HistoricalEvaluationDeclaration::new(
                            BridgeTruthViewSelector::branch_head(branch_identity),
                            BridgeReplayMode::Enabled,
                            fixture.fixture.policy().diagnostics_tier(),
                            BridgeDeliveryIntent::PrepareSignalEvaluation,
                        ),
                        resource_request,
                    )?,
                };

                Ok(RunRecord {
                    schema_version: RecordSchemaVersion::V1,
                    run_id: run_id_value,
                    scenario_id: scenario_id_value,
                    adapter_name: self.adapter_name().to_string(),
                    scenario_name: fixture.name.clone(),
                    profile_name: profile.name.clone(),
                    time_marker: profile.time_marker.clone(),
                    feed_batch: request.feed_batch.clone(),
                    execution_mode: profile.execution_mode,
                    diagnostics_level: profile.diagnostics_level,
                    status: RunStatus::Succeeded,
                    outcome: RunOutcome::Completed,
                    budget_usage: None,
                    requested_targets: request.targets.clone(),
                    target_statuses: request
                        .targets
                        .iter()
                        .map(|target| TargetStatusRecord {
                            target: target.clone(),
                            status: ObservationStatus::Validated,
                            detail: None,
                        })
                        .collect(),
                    changed_targets: request.targets.clone(),
                    attachments: Vec::new(),
                    summary: terminal_report_export::execution_summary_json(&execution),
                    extensions: terminal_report_export::execution_extensions_json(
                        &execution,
                        runtime_bridge,
                    ),
                })
            },
        )
    }

    fn capture_snapshot(
        &self,
        runtime: &Self::Runtime,
        fixture: &ScenarioFixture<Self::Fixture>,
        request: &ExecutionRequest<Self::TargetId>,
        profile: &ExecutionProfile,
    ) -> Result<SnapshotRecord<Self::TargetId>, Self::Error> {
        snapshot_capture::capture_bridge_snapshot_record(
            self.adapter_name(),
            runtime,
            fixture,
            request,
            profile,
        )
    }
}

mod runtime_loading;
mod snapshot_capture;
mod terminal_report_export;
use execution::{
    execute_historical_request, harness_target_from_id, HarnessExecution, HarnessTarget,
};
mod execution;
