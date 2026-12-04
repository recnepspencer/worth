use super::ApplicationCommitMode;
use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
use worth_query_admission::facade::basis::{
    admit_basis_capability, evaluate_basis_mutation_preparation_eligibility,
    normalize_raw_basis_intent, BasisOperationLane, MutationPreparationLaneWitness, RawBasisIntent,
};
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    start_reserved_direct_resource_attempt, ProductRuntimeInternalPort as _,
};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_bridge::facade::{
    BridgeDeliveryIntent, BridgeReplayMode, BridgeTruthViewSelector,
    HistoricalEvaluationDeclaration, SnapshotReadPacket,
};

use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitOutcome;
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage as DenialStage;
use crate::domain_computation::primary_graph::application_attempt::provider_execution::provider_denial::{denied, denied_with_detail};
use super::{LocalWorkflowSettlementPublication, WorthQueryPreparedApplicationCommit};
use worth_query_execution_runtime::facade::ports::ApplicationOperationBindingInternalPort as _;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryApplicationRuntimeCore;
use crate::domain_computation::provider_session::{WorthQueryManagedGraphWorkSession, WorthQueryMutationRunBinding};
use crate::domain_computation::WorthQueryRunningDirectRun;
use crate::domain_computation::authorization::WorthQueryAdmittedOperation;
use crate::domain_computation::primary_graph::application_attempt::{
    provider_binding::WorthQueryPreparedApplicationProviderAttempt,
    snapshot_lease::WorthQueryApplicationSnapshotLease,
    WorthQueryApplicationIdempotencyBinding,
};
use crate::domain_computation::primary_graph::application_attempt::provider_execution::WorthQueryApplicationAttemptBasis;
use crate::domain_computation::{
    WorthQueryExecutionBoundOperationAuthority, WorthQueryManagedRunTerminalKind,
    WorthQueryManagedTruthReadRequest,
};

pub mod completion_storage;
pub mod progression;

pub struct WorthQueryRunningApplicationCommit<
    Schema,
    Operation,
    Input,
    Scope,
> {
    completion_storage: completion_storage::ApplicationCommitCompletionStorage,
    mode: ApplicationCommitMode,
    coupled_outputs: crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemands,
    admission: crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation<
        Schema,
        Operation,
        Input,
        Scope,
    >,
    lease: WorthQueryApplicationSnapshotLease,
    provider_attempt: WorthQueryPreparedApplicationProviderAttempt,
    outcome_identity: crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitOutcomeIdentity,
    workflow_settlement_publication: Option<LocalWorkflowSettlementPublication>,
    authorization: crate::domain_computation::authorization::WorthQueryProviderCommitAuthorization,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    running: crate::domain_computation::WorthQueryRunningDirectRun,
    mutation_run: crate::domain_computation::provider_session::WorthQueryMutationRunBinding,
    attempt_basis: WorthQueryApplicationAttemptBasis,
    aftermath_causality: Option<
        crate::domain_computation::application_aftermath::WorthQueryPendingAftermathCausality,
    >,
}

pub fn start_managed_application_commit<Schema, Operation, Input, Scope>(
    phase: &WorthQueryAdvancementPhase<'_>,

    application: &dyn crate::ports::ApplicationRuntimeRef<Schema>,
    prepared: WorthQueryPreparedApplicationCommit<Schema, Operation, Input, Scope>,
) -> Result<
    WorthQueryRunningApplicationCommit<Schema, Operation, Input, Scope>,
    WorthQueryApplicationCommitOutcome,
>
where
    Schema: ApplicationSchema,
{
    start_application_commit(phase, application, prepared, ApplicationCommitMode::Publish)
}

pub(super) fn start_application_commit<Schema, Operation, Input, Scope>(
    phase: &WorthQueryAdvancementPhase<'_>,
    application: &dyn crate::ports::ApplicationRuntimeRef<Schema>,
    prepared: WorthQueryPreparedApplicationCommit<Schema, Operation, Input, Scope>,
    mode: ApplicationCommitMode,
) -> Result<
    WorthQueryRunningApplicationCommit<Schema, Operation, Input, Scope>,
    WorthQueryApplicationCommitOutcome,
>
where
    Schema: ApplicationSchema,
{
    let application = application.runtime_inner();
    let WorthQueryPreparedApplicationCommit {
        coupled_outputs,
        mut admission,
        lease,
        provider_attempt,
        outcome_identity,
        workflow_settlement_publication,
        effect_posture,
        native_reference_invariants,
        authorization,
        idempotency,
        aftermath_causality,
    } = prepared;
    let idempotency = *idempotency;
    let (execution, completion_storage) =
        prepare_commit_start(phase, &application.runtime, mode, &coupled_outputs)?;
    let attempt_basis = WorthQueryApplicationAttemptBasis::capture(
        application,
        &admission,
        lease.snapshot(),
        lease.product(),
        execution.allocation_policy(),
    )?;
    let operation = bind_execution_operation(
        &application.runtime,
        application.installed_schema.owner(),
        admission.reentry_parts().0,
        &lease,
        effect_posture,
        &native_reference_invariants,
        execution,
    )?;
    let (running, mutation_run) = start_commit_run(
        &application.runtime,
        admission.graph_work_mut(),
        &operation,
        &lease,
        mode,
        execution,
    )?;
    Ok(WorthQueryRunningApplicationCommit {
        completion_storage,
        mode,
        coupled_outputs,
        admission,
        lease,
        provider_attempt,
        outcome_identity,
        workflow_settlement_publication,
        authorization,
        idempotency,
        running,
        mutation_run,
        attempt_basis,
        aftermath_causality,
    })
}

fn prepare_commit_start<'scope>(
    phase: &WorthQueryAdvancementPhase<'scope>,
    runtime: &WorthQueryApplicationRuntimeCore,
    mode: ApplicationCommitMode,
    coupled_outputs: &crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemands,
) -> Result<
    (
        worth_execution::ExecutionRequest<'scope, 'scope>,
        completion_storage::ApplicationCommitCompletionStorage,
    ),
    WorthQueryApplicationCommitOutcome,
> {
    if mode.is_dry_run() && coupled_outputs.is_declared() {
        return Err(denied_with_detail(
            DenialStage::ProposalBinding,
            "dry-run requires an intent without coupled or authored publication stages",
        ));
    }
    let execution = phase
        .execution_request_for(&runtime.product_runtime)
        .map_err(|foreign| {
            worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::from(foreign)
                .into_commit_outcome()
        })?;
    let storage = completion_storage::ApplicationCommitCompletionStorage::prepare(&execution)?;
    Ok((execution, storage))
}

fn start_commit_run(
    runtime: &WorthQueryApplicationRuntimeCore,
    graph_work: &mut WorthQueryManagedGraphWorkSession,
    operation: &WorthQueryExecutionBoundOperationAuthority,
    lease: &WorthQueryApplicationSnapshotLease,
    mode: ApplicationCommitMode,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Result<
    (WorthQueryRunningDirectRun, WorthQueryMutationRunBinding),
    WorthQueryApplicationCommitOutcome,
> {
    let reserved = graph_work
        .take_operation_capacity()
        .ok_or_else(|| denied(DenialStage::ResourceAdmission))?;
    let attempt = start_reserved_direct_resource_attempt(runtime.execution(), operation, reserved)
        .map_err(|_| denied(DenialStage::ResourceAdmission))?;
    let read_request = WorthQueryManagedTruthReadRequest::for_product(
        lease.product(),
        SnapshotReadPacket::new(Vec::new()),
    );
    let request_bridge = runtime.bridge.ordinary().fork_managed_request_lane();
    let run_admission = runtime
        .execution()
        .managed_run_admission(&request_bridge, runtime.product_runtime.source());
    let running = if mode.is_dry_run() {
        run_admission.admit_application_dry_run(operation, attempt, read_request, execution)
    } else {
        run_admission.admit_direct(operation, attempt, read_request, execution)
    }
        .map_err(|failure| {
            let kind = failure.kind();
            let detail = format!("{:?}: {}", kind, failure.detail());
            failure.release();
            match kind {
                crate::domain_computation::WorthQueryManagedDirectRunAdmissionFailureKind::ReadExecution(cause) => WorthQueryApplicationCommitOutcome::Denied(crate::domain_computation::primary_graph::application_attempt::provider_compare_denial::provider_session_execution_denied(cause, DenialStage::ManagedRunAdmission, detail)),
                _ => denied_with_detail(DenialStage::ManagedRunAdmission, detail),
            }
        })?
        .start();
    let Some(mutation_run) = graph_work.bind_mutation_run(&running) else {
        let _ = running
            .terminal(WorthQueryManagedRunTerminalKind::Failed)
            .cleanup();
        return Err(denied(DenialStage::ManagedRunAdmission));
    };
    Ok((running, mutation_run))
}

fn bind_execution_operation(
    runtime: &WorthQueryApplicationRuntimeCore,
    installed_owner: &str,
    admission: &WorthQueryAdmittedOperation,
    lease: &WorthQueryApplicationSnapshotLease,
    effect_posture: crate::domain_computation::provider_session::WorthQueryApplicationEffectPosture,
    native_reference_invariants: &worth_query_installation::facade::WorthQueryInvariantExecutionContract,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Result<WorthQueryExecutionBoundOperationAuthority, WorthQueryApplicationCommitOutcome> {
    let snapshot = lease.snapshot();
    runtime
        .primary_provider
        .observe_managed_application_bridge_plan();
    let branch = admission.graph_work().branch().truth().clone();
    let bridge_snapshot = lease
        .product()
        .bridge_source_observation()
        .snapshot_identity()
        .clone();
    let bridge = runtime.bridge.ordinary();
    bridge
        .plan_truth_view_packet(
            HistoricalEvaluationDeclaration::new(
                BridgeTruthViewSelector::branch_snapshot(branch, bridge_snapshot),
                BridgeReplayMode::Disabled,
                bridge.policy().diagnostics_tier(),
                BridgeDeliveryIntent::PrepareSignalEvaluation,
            ),
            SnapshotReadPacket::new(Vec::new()),
            execution,
        )
        .map_err(|_| denied(DenialStage::BridgePlanning))?;
    let normalized = normalize_raw_basis_intent(
        RawBasisIntent::BranchSnapshot {
            branch_identity: admission.graph_work_branch().0.clone(),
            snapshot_identity: format!(
                "relational-snapshot:{}:{}",
                snapshot.snapshot_id().0,
                snapshot.version_id().0
            ),
        },
        MutationPreparationLaneWitness::lane_name(),
    )
    .map_err(|_| denied(DenialStage::BasisAdmission))?;
    let basis = evaluate_basis_mutation_preparation_eligibility(normalized)
        .map(admit_basis_capability)
        .map_err(|_| denied(DenialStage::BasisAdmission))?;
    WorthQueryExecutionBoundOperationAuthority::bind_application_parts(
        runtime.execution(),
        installed_owner,
        admission.retain_installed_operation_fingerprint(),
        admission.operation().into(),
        admission.retain_resource_binding_identity(),
        &basis,
        &admission.retain_graph_contract(),
        runtime.primary_graph_authority(),
        runtime.primary_provider.application_resource_support(),
        admission.graph_work_session_identity(),
        admission.graph_work_managed_run_identity(),
        admission.admission_identity(),
        admission.binding_identity(),
        snapshot,
        lease.product(),
        effect_posture,
        native_reference_invariants,
    )
    .map_err(|detail| denied_with_detail(DenialStage::InvariantExecution, detail))
}

pub mod court_doors_for_test;
pub use completion_storage::WorthQueryManagedPhaseStorageForTest;
#[cfg(test)]
#[path = "running_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
