//! Installed producer dispatch retains the normal typed attempt through assembly.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::{
    inspect_coupled_application, register_coupled_application, InspectedCoupledWriter,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_relational::facade::{
    mvcc::{RelationalAuthoredCoupledCandidate, RelationalCoupledProducerPosture},
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead},
    transactions::WorkerIntentBatch,
};

mod relation_reconciliation;

pub struct PreparedCoupledWriter<'run, Schema> {
    pub writer: InspectedCoupledWriter<'run, Schema>,
    pub publication: RelationalCoupledProducerPosture,
    pub batch: WorkerIntentBatch,
    pub content: worth_relational::facade::content::RelationalContentAttachments,
    pub naming: Option<worth_relational::facade::lineage::CommitNamingPlan>,
}

pub trait InstalledCoupledProducerExecutor<Schema> {
    fn prepare_coupled_commit<'run>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        writer: crate::domain_computation::primary_graph::application_attempt::ApprovedCoupledWriter<'run, Schema>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<
        crate::domain_computation::primary_graph::application_attempt::CommitPreparedCoupledWriter<
            'run,
            Schema,
        >,
        crate::domain_computation::primary_graph::WorthQueryApplicationCommitOutcome,
    >;
    fn complete_coupled_writer(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        writer: crate::domain_computation::primary_graph::application_attempt::CommitPreparedCoupledWriter<'_, Schema>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
        unpublished: Option<&crate::domain_computation::WorthQueryProductUnpublishedApplication>,
    ) -> crate::domain_computation::primary_graph::WorthQueryApplicationCommitOutcome;
    fn authorize_coupled_writer(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        writer: &crate::domain_computation::primary_graph::application_attempt::CommitPreparedCoupledWriter<'_, Schema>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<(), worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial>;

    fn read_coupled_source(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        before: &crate::basis::WorthQueryProductBranchLease,
        before_pin: &RelationalPinnedRead,
        demand: &crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemand,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        purpose: CoupledSourceReadPurpose,
    ) -> Result<CoupledSourceRead, CoupledSourceReadStop>;

    fn prepare_coupled_writer<'run>(
        &self,
        phase: &'run WorthQueryAdvancementPhase<'_>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        before: &crate::basis::WorthQueryProductBranchLease,
        before_pin: &RelationalPinnedRead,
        candidate: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        own_outputs: Option<
            &worth_relational::facade::runtime::RelationalPinnedRead<
                worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
            >,
        >,
        participants: &dyn crate::domain_computation::primary_graph::provider::AppliedOutputParticipants,
        assembly: &worth_relational::facade::mvcc::RelationalAuthoredCoupledCandidate<'_>,
        source: ErasedAppliedProducerSource,
        edition: super::super::InstalledProducerEdition,
        captured: Option<(Box<dyn CapturedProducerInputRead>, std::any::TypeId)>,
    ) -> Result<PreparedCoupledWriter<'run, Schema>, ProducerExecutionStop>;

    fn capture_coupled_inputs(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        before: &crate::basis::WorthQueryProductBranchLease,
        before_pin: &RelationalPinnedRead,
        candidate: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        source: ErasedAppliedProducerSource,
        edition: super::super::InstalledProducerEdition,
        component: std::any::TypeId,
        own_outputs: Option<
            &worth_relational::facade::runtime::RelationalPinnedRead<
                worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
            >,
        >,
    ) -> Result<Box<dyn CapturedProducerInputRead>, ProducerExecutionStop>;
}
impl<Schema, Binding> InstalledCoupledProducerExecutor<Schema>
    for TypedInstalledProducer<Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: WorthQueryApplicationProducerBinding<Schema>,
    SourceValue<Schema, Binding>:
        crate::domain_computation::primary_graph::WorthQueryApplicationProjection<
            Schema,
            SourceQuery<Schema, Binding>,
        >,
{
    fn prepare_coupled_commit<'run>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        writer: crate::domain_computation::primary_graph::application_attempt::ApprovedCoupledWriter<'run, Schema>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<
        crate::domain_computation::primary_graph::application_attempt::CommitPreparedCoupledWriter<
            'run,
            Schema,
        >,
        crate::domain_computation::primary_graph::WorthQueryApplicationCommitOutcome,
    > {
        writer.prepare(execution, phase, runtime, coordination)
    }
    fn complete_coupled_writer(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        writer: crate::domain_computation::primary_graph::application_attempt::CommitPreparedCoupledWriter<'_, Schema>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
        unpublished: Option<&crate::domain_computation::WorthQueryProductUnpublishedApplication>,
    ) -> crate::domain_computation::primary_graph::WorthQueryApplicationCommitOutcome {
        writer.complete(execution, phase, runtime, coordination, unpublished)
    }
    fn authorize_coupled_writer(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        writer: &crate::domain_computation::primary_graph::application_attempt::CommitPreparedCoupledWriter<'_, Schema>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<(), worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial>
    {
        writer.authorize(execution, runtime, coordination)
    }
    fn read_coupled_source(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        before: &crate::basis::WorthQueryProductBranchLease,
        before_pin: &RelationalPinnedRead,
        demand: &crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemand,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        purpose: CoupledSourceReadPurpose,
    ) -> Result<CoupledSourceRead, CoupledSourceReadStop> {
        coupled_source::read::<Schema, Binding>(
            self, execution, runtime, principal, request, before, before_pin, demand, candidate,
            purpose,
        )
    }
    fn prepare_coupled_writer<'run>(
        &self,
        phase: &'run WorthQueryAdvancementPhase<'_>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        before: &crate::basis::WorthQueryProductBranchLease,
        before_pin: &RelationalPinnedRead,
        candidate: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        own_outputs: Option<
            &worth_relational::facade::runtime::RelationalPinnedRead<
                worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
            >,
        >,
        participants: &dyn crate::domain_computation::primary_graph::provider::AppliedOutputParticipants,
        assembly: &worth_relational::facade::mvcc::RelationalAuthoredCoupledCandidate<'_>,
        source: ErasedAppliedProducerSource,
        edition: super::super::InstalledProducerEdition,
        captured: Option<(Box<dyn CapturedProducerInputRead>, std::any::TypeId)>,
    ) -> Result<PreparedCoupledWriter<'run, Schema>, ProducerExecutionStop> {
        let captured = captured
            .map(|(inputs, component)| {
                let inputs: Box<dyn std::any::Any> = inputs;
                inputs
                    .downcast::<super::input_preparation::PreparedProducerInputs<Schema, Binding>>()
                    .map(|inputs| (*inputs, component))
                    .map_err(|_| {
                        denial(
                            WorthQueryOutputDemandDenialKind::ForeignSource,
                            Binding::IDENTITY,
                        )
                    })
            })
            .transpose()?;
        let predecessor = source.predecessor.clone();
        let execution = phase
            .checked_execution_request_for(&runtime.product_runtime)
            .map_err(|stop| {
                denial(
                    WorthQueryOutputDemandDenialKind::ExecutionRequest(stop),
                    Binding::IDENTITY,
                )
            })?;
        let prepared = coupled_preparation::prepare::<Schema, Binding>(
            self,
            phase,
            coordination,
            runtime,
            principal,
            request,
            before,
            before_pin,
            candidate,
            own_outputs,
            participants,
            assembly,
            source,
            predecessor.as_ref(),
            edition,
            captured,
        )?;
        let registered = register_coupled_application::<Schema, Binding::Operation>(
            &execution, phase, runtime, prepared,
        )
        .map_err(|outcome| coupled_preparation::preparation_denial(Binding::IDENTITY, outcome))?;
        let (writer, publication, mut batch, content, naming) = inspect_coupled_application::<
            Schema,
            Binding,
        >(
            &execution,
            phase,
            runtime,
            registered,
            candidate,
            own_outputs,
            predecessor,
        )
        .map_err(|outcome| coupled_preparation::preparation_denial(Binding::IDENTITY, outcome))?;
        if Binding::FRESH_EVALUATION
            && let Err(stop) = relation_reconciliation::replace(
                &execution,
                self.mutation.operation().contracts().touches().scopes(),
                &publication,
                &mut batch,
                |name| {
                    runtime
                        .primary_provider
                        .graph_ref()
                        .layout_ref()
                        .relation(name)
                        .map(|relation| relation.kind)
                },
            )
        {
            writer.abort(&execution, phase, runtime);
            return Err(stop);
        }
        Ok(PreparedCoupledWriter {
            writer,
            publication,
            batch,
            content,
            naming,
        })
    }

    fn capture_coupled_inputs(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        before: &crate::basis::WorthQueryProductBranchLease,
        before_pin: &RelationalPinnedRead,
        candidate: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        source: ErasedAppliedProducerSource,
        edition: super::super::InstalledProducerEdition,
        component: std::any::TypeId,
        own_outputs: Option<
            &worth_relational::facade::runtime::RelationalPinnedRead<
                worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
            >,
        >,
    ) -> Result<Box<dyn CapturedProducerInputRead>, ProducerExecutionStop> {
        let owner = self.input_capture.ok_or_else(|| {
            denial(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                Binding::IDENTITY,
            )
        })?;
        (owner.admit)(
            self,
            phase,
            runtime,
            principal,
            request,
            before,
            before_pin,
            candidate,
            source,
            edition,
            component,
            own_outputs,
        )
    }
}
