use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::CommitOutcomeIdentityInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;

use super::super::super::provider_binding::installed_preimage_demand;
use super::super::super::{
    WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitOutcome,
    WorthQueryApplicationEffectProgram, WorthQueryApplicationIdempotencyBinding,
};
use super::super::elevation_currentness::WorthQueryElevationCommitCurrentness;
use super::super::outcome::commit_outcome_from_authorization_denial;
use super::super::provider_denial::{denied, denied_with_detail};
use crate::domain_computation::application_aftermath::WorthQueryPendingAftermathCausality;
use crate::domain_computation::authorization::WorthQueryProviderCommitAuthorization;
use crate::domain_computation::primary_graph::application_attempt::{
    effect_program::WorthQueryApplicationRealizedEffect,
    provider_binding::WorthQueryPreparedApplicationProviderAttempt,
    snapshot_lease::WorthQueryApplicationSnapshotLease,
};
use crate::domain_computation::primary_graph::provider::WorthQueryProviderIdempotencyResolution;
use crate::domain_computation::primary_graph::{
    WorthQueryAdmittedApplicationOperation, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage as DenialStage;

mod commit_mode;
use commit_mode::ApplicationCommitMode;
pub mod entry_custody;
pub use entry_custody::{CurrentCommitProgram, ReadmittedCommitProgram};
pub mod currentness;
pub mod domain_value_write;
pub mod local_workflow_settlement;
pub mod native_reference_invariants;
use currentness::{
    readmit_current_basis, select_current_product, validate_elevation_currentness,
    validate_operation_currentness, validate_workflow_deadline,
};
pub mod running;
pub use local_workflow_settlement::LocalWorkflowSettlementPublication;

pub struct WorthQueryPreparedApplicationCommit<
    Schema,
    Operation,
    Input,
    Scope,
> {
    coupled_outputs: crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemands,
    admission: crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation<
        Schema,
        Operation,
        Input,
        Scope,
    >,
    lease: WorthQueryApplicationSnapshotLease,
    provider_attempt: WorthQueryPreparedApplicationProviderAttempt,
    outcome_identity: super::super::super::WorthQueryApplicationCommitOutcomeIdentity,
    workflow_settlement_publication: Option<LocalWorkflowSettlementPublication>,
    effect_posture: crate::domain_computation::provider_session::WorthQueryApplicationEffectPosture,
    native_reference_invariants:
        worth_query_installation::facade::WorthQueryInvariantExecutionContract,
    authorization: WorthQueryProviderCommitAuthorization,
    // Own the expanded envelope proof without inflating the prepared phase frame.
    idempotency: Box<WorthQueryApplicationIdempotencyBinding>,
    aftermath_causality: Option<
        crate::domain_computation::application_aftermath::WorthQueryPendingAftermathCausality,
    >,
}

pub enum WorthQueryApplicationCommitPreparation<Schema, Operation, Input, Scope> {
    Ready(WorthQueryPreparedApplicationCommit<Schema, Operation, Input, Scope>),
    Terminal(WorthQueryApplicationCommitOutcome),
}

pub struct WorthQueryApplicationCommitPreparationRequest<
    'a,
    'phase,
    'request,
    Schema,
    Operation,
    Input,
    Scope,
> {
    coordination: Option<&'a crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'a>>,
    entry: CurrentCommitProgram<
        'a,
        'phase,
        'request,
        Schema,
        WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
    >,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    expected_head: Option<&'a worth_query_execution_contracts::facade::WorthQueryExpectedHead>,
    elevation_currentness: Option<WorthQueryElevationCommitCurrentness>,
    aftermath_causality: Option<WorthQueryPendingAftermathCausality>,
}

impl<'a, 'phase, 'request, Schema, Operation, Input, Scope>
    WorthQueryApplicationCommitPreparationRequest<
        'a,
        'phase,
        'request,
        Schema,
        Operation,
        Input,
        Scope,
    >
{
    pub fn under_coordination(
        mut self,
        coordination: &'a crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'a>,
    ) -> Self {
        self.coordination = Some(coordination);
        self
    }

    fn at_expected_head(
        mut self,
        expected: Option<&'a worth_query_execution_contracts::facade::WorthQueryExpectedHead>,
    ) -> Self {
        self.expected_head = expected;
        self
    }

    pub fn new(
        entry: CurrentCommitProgram<
            'a,
            'phase,
            'request,
            Schema,
            WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
        >,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        elevation_currentness: Option<WorthQueryElevationCommitCurrentness>,
        aftermath_causality: Option<WorthQueryPendingAftermathCausality>,
    ) -> Self {
        Self {
            coordination: None,
            expected_head: None,
            entry,
            idempotency,
            elevation_currentness,
            aftermath_causality,
        }
    }
}

struct WorthQueryProviderAttemptPreparation {
    inbound_completion: Option<std::sync::Arc<crate::domain_computation::application_aftermath::WorthQueryAcceptedInboundOccurrence>>,
    savepoint_transaction: Option<Box<worth_query_execution_attempt::facade::ports::SavepointTransaction>>,
    workflow_origin: Option<crate::domain_computation::primary_graph::workflow::operation_output::WorkflowOperationOrigin>,
    local_action_settlement: Option<super::super::super::workflow_transition_program::LocalActionSettlementProof>,
    body_external_emission: Option<crate::domain_computation::primary_graph::operation_body::emission::BodyExternalEffectSelection>,
    required_output_demand: Option<crate::domain_computation::primary_graph::RequiredOutputDemandContext>,
    installed_read_scopes: crate::domain_computation::primary_graph::application_attempt::CompletedReadScopes,
    effect_routes: super::super::super::CompletedFactRoutes,
    application_projection: Option<std::sync::Arc<crate::domain_computation::primary_graph::application_attempt::CompletedFactProjection>>,
    original_read: Option<std::sync::Arc<crate::domain_computation::primary_graph::application_attempt::CompletedOriginalRead>>,
    consumed_outputs: Vec<worth_query_execution_lineage::facade::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence>,
    effects: Vec<WorthQueryApplicationRealizedEffect>,
    blob_promotion: Option<worth_runtime_world::facade::BlobPromotion>,
    content_attachments: worth_relational::facade::content::RelationalContentAttachments,
    application_effect_count: usize,
    preimage_demand: Option<worth_query_installation::facade::InstalledPreImageDemand>,
    conditional_definition:
        Option<crate::domain_computation::primary_graph::product_operation::WorthQueryCheckedApplicationConditionalDefinition>,
    effect_posture: crate::domain_computation::provider_session::WorthQueryApplicationEffectPosture,
    output_correspondence: super::super::super::effect_program::output_correspondence::WorthQueryApplicationOutputCorrespondenceCandidate,
    persistent_names: worth_query_execution_naming::facade::AuthoredOperationNaming,
    retain_output_demand_observation: bool,
    retain_client_observation: bool,
    producer_required_invariants:
        &'static [crate::domain_computation::primary_graph::WorthQueryProducerInvariantRequirement],
    output_currentness_facts: Option<super::super::super::OutputCurrentnessFacts>,
    workflow_settlement: Option<
        crate::domain_computation::primary_graph::application_attempt::read_set::WorkflowOperationBindingProof,
    >,
    // Last to drop: physical backing releases before its retained grant.

}

struct WorthQueryCurrentApplicationCommit<Schema, Operation, Input, Scope> {
    coupled_outputs: crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemands,
    admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    lease: WorthQueryApplicationSnapshotLease,
    provider: WorthQueryProviderAttemptPreparation,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    aftermath_causality: Option<WorthQueryPendingAftermathCausality>,
    workflow_approval_authority:
        Option<crate::domain_computation::authorization::WorthQueryWorkflowApprovalAuthorityBasis>,
}

#[inline(never)]
fn prepare_authorized_application_commit<Schema, Operation, Input, Scope>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    current: WorthQueryCurrentApplicationCommit<Schema, Operation, Input, Scope>,
) -> WorthQueryApplicationCommitPreparation<Schema, Operation, Input, Scope>
where
    Schema: ApplicationSchema,
{
    let WorthQueryCurrentApplicationCommit {
        coupled_outputs,
        mut admission,
        lease,
        provider,
        idempotency,
        aftermath_causality,
        workflow_approval_authority,
    } = current;
    let Some(outcome_identity) =
        super::super::super::WorthQueryApplicationCommitOutcomeIdentity::mint()
    else {
        return terminal(denied(DenialStage::ProposalBinding));
    };
    let (provider, workflow_settlement_publication) = match provider
        .stage_local_workflow_settlement(
            &admission,
            outcome_identity,
            application.product_runtime.owner_ref().owner_identity(),
        ) {
        Ok(prepared) => prepared,
        Err(denial) => {
            return terminal(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::workflow_settlement_denied(&denial),
            ))
        }
    };
    let authorization = match take_commit_authorization(application, &mut admission) {
        Ok(authorization) => authorization,
        Err(outcome) => return terminal(outcome),
    }
    .with_workflow_approval_authority(workflow_approval_authority);
    let mutation_partition = match &provider.savepoint_transaction {
        Some(transaction) => Some(transaction.issued_mutation_partition()),
        None => application.issue_application_mutation_partition(),
    };
    let Some(mutation_partition) = mutation_partition else {
        return terminal(denied(DenialStage::ProposalBinding));
    };
    let effect_posture = provider.effect_posture;
    let native_reference_invariants = match native_reference_invariants::derive(
        application.primary_provider.graph_ref().layout_ref(),
        &application.installed_schema,
        &provider.effects,
    ) {
        Ok(requirements) => requirements,
        Err(detail) => {
            return terminal(denied_with_detail(DenialStage::InvariantExecution, detail))
        }
    };
    let provider_attempt = match prepare_application_provider_attempt(
        &application.primary_provider,
        &lease,
        provider,
        mutation_partition,
    ) {
        Ok(prepared) => prepared,
        Err(denial) => {
            return terminal(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::effect_lowering_denied(&denial),
            ))
        }
    };
    WorthQueryApplicationCommitPreparation::Ready(WorthQueryPreparedApplicationCommit {
        coupled_outputs,
        admission,
        lease,
        provider_attempt,
        outcome_identity,
        workflow_settlement_publication,
        effect_posture,
        native_reference_invariants,
        authorization,
        idempotency: Box::new(idempotency),
        aftermath_causality,
    })
}

pub mod provider_attempt;
use provider_attempt::prepare_application_provider_attempt;

fn take_commit_authorization<Schema, Operation, Input, Scope>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    admission: &mut WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
) -> Result<WorthQueryProviderCommitAuthorization, WorthQueryApplicationCommitOutcome> {
    admission
        .take_authorization_dependencies(application.authorization.bridge())
        .map_err(|denial| denied_with_detail(DenialStage::DecisionReadSet, denial.to_string()))
}

fn bind_commit_idempotency<Schema, Operation, Input, Scope>(
    admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    conditional_definition: Option<
        &crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationConditionalDefinition,
    >,
    idempotency: WorthQueryApplicationIdempotencyBinding,
) -> WorthQueryApplicationIdempotencyBinding {
    idempotency
        .bind_admission(admission)
        .bind_conditional_definition(
            conditional_definition.map(
                worth_query_execution_attempt::facade::ports::AdmittedApplicationConditionalDefinitionInternalPort::identity,
            ),
        )
}

mod retained_idempotency;
use retained_idempotency::resolve_retained_idempotency;

const fn terminal<Schema, Operation, Input, Scope>(
    outcome: WorthQueryApplicationCommitOutcome,
) -> WorthQueryApplicationCommitPreparation<Schema, Operation, Input, Scope> {
    WorthQueryApplicationCommitPreparation::Terminal(outcome)
}

pub use running::progression::coupled::{
    inspect_authored_application, inspect_coupled_application, prepare_coupled_application,
    register_coupled_application, ApprovedCoupledWriter, CommitPreparedCoupledWriter,
    InspectedAuthoredApplication, InspectedCoupledWriter,
};

pub mod court_doors_for_test;
pub use running::WorthQueryManagedPhaseStorageForTest;
#[cfg(test)]
#[path = "prepared_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
