//! Keep each actual producer's typed admission through the shared publication.
use super::super::super::{
    entry_custody::prepare_application_commit, WorthQueryApplicationCommitPreparation,
    WorthQueryApplicationCommitPreparationRequest,
};
use super::super::start_managed_application_commit;
use super::commit_resolution::WorthQueryAuthorizedCompareContext;
use super::*;
use crate::domain_computation::application_aftermath::WorthQueryDispatchOutboxRecord;
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding;
use crate::domain_computation::primary_graph::output_lineage::ProducerHandlerPreparation;
use crate::domain_computation::primary_graph::provider::{
    OriginalCompletionReceiver, WorthQueryApplicationBranchCommitCoordination,
    WorthQueryPrimaryGraphProvider,
};
use crate::domain_computation::provider_session::{
    ManagedGraphWorkSessionPrimaryExt as _, WorthQueryProviderSessionTerminalBinding,
};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;
use worth_relational::facade::identity::EntityId;

use crate::domain_computation::primary_graph::{
    WorthQueryApplicationCommitOutcome, WorthQueryPrimaryGraphApplicationRuntime,
};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationEffectProgram, WorthQueryApplicationIdempotencyBinding,
};
use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationScopeBinding,
};
use worth_query_installation::facade::ApplicationSchema;

type Operation<S, B> = <B as ApplicationMutationBinding<S>>::Operation;
type Input<S, B> = <B as ApplicationMutationBinding<S>>::Input;
type Scope<S, B> = <<B as ApplicationMutationBinding<S>>::ScopeBinding as ApplicationMutationScopeBinding<S>>::Scope;

/// Erasure retains this nominal typed owner, including the complete admission
/// brand. Only the installed executor for the same binding can recover it.
pub struct CoupledMutationAttempt<S: ApplicationSchema, B: ApplicationMutationBinding<S>> {
    commit: WorthQueryRunningApplicationCommit<S, Operation<S, B>, Input<S, B>, Scope<S, B>>,
    source: Option<
        crate::domain_computation::primary_graph::application_query::AppliedSourcePublication,
    >,
    marker: std::marker::PhantomData<fn() -> B>,
}

pub fn prepare_coupled_application<S, B>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    phase: &WorthQueryAdvancementPhase<'_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    program: WorthQueryApplicationEffectProgram<S, Operation<S, B>, Input<S, B>, Scope<S, B>>,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    source: Option<
        crate::domain_computation::primary_graph::application_query::AppliedSourcePublication,
    >,
) -> Result<Box<CoupledMutationAttempt<S, B>>, WorthQueryApplicationCommitOutcome>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
    B::Input: Clone + Send + Sync,
{
    let entry = application.validate_commit_program_in_advancement(phase, program)?;
    let prepared = match prepare_application_commit(
        execution,
        WorthQueryApplicationCommitPreparationRequest::new(entry, idempotency, None, None)
            .under_coordination(coordination),
    ) {
        WorthQueryApplicationCommitPreparation::Ready(prepared) => prepared,
        WorthQueryApplicationCommitPreparation::Terminal(outcome) => return Err(outcome),
    };
    let commit = start_managed_application_commit(phase, application, prepared)?;
    Ok(Box::new(CoupledMutationAttempt::<S, B> {
        commit,
        source,
        marker: std::marker::PhantomData,
    }))
}

/// Session custody can borrow the outer advancement while the actual admission
/// remains nominally typed and owned by its installed producer executor.
pub struct RegisteredCoupledWriter<'run, S> {
    source: Option<crate::domain_computation::primary_graph::application_query::AppliedSourcePublication>,
    coupled_outputs: crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemands,
    authority: Box<dyn CoupledWriterAuthority<S>>,
    registered: WorthQueryRegisteredProviderAttempt<'run>,
    returned: crate::domain_computation::provider_session::ReturnedProviderDirectRun,
    cleanup: WorthQueryApplicationMutationCleanupOwner,
    lease: WorthQueryApplicationSnapshotLease,
    original_completion:
        crate::domain_computation::primary_graph::provider::OriginalCompletionReceiver,
    completion_storage: super::super::completion_storage::ApplicationCommitCompletionStorage,
}
struct CoupledWriterAdmission<S: ApplicationSchema, B: ApplicationMutationBinding<S>> {
    admission: crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation<
        S,
        Operation<S, B>,
        Input<S, B>,
        Scope<S, B>,
    >,
    authorization:
        crate::domain_computation::authorization::WorthQueryRegisteredCommitAuthorization,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    marker: std::marker::PhantomData<fn() -> B>,
}

struct WriterComparison<'a> {
    pub provider: &'a WorthQueryPrimaryGraphProvider,
    pub original_completion: &'a OriginalCompletionReceiver,
    pub product: WorthQueryProductPublicationBinding,
    pub dispatch_outbox: Option<WorthQueryDispatchOutboxRecord>,
    pub terminal: WorthQueryProviderSessionTerminalBinding,
    pub coordination: &'a WorthQueryApplicationBranchCommitCoordination<'a>,
}

trait CoupledWriterAuthority<S> {
    fn request(&self) -> &WorthQueryRequestScope;
    fn authored_stage(&self) -> bool;
    fn scope(&self) -> EntityId;
    fn take_handler(&mut self) -> Option<ProducerHandlerPreparation>;
    fn authorize(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        coordination: &WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial>;
    fn comparison<'a>(
        &'a self,
        comparison: WriterComparison<'a>,
    ) -> WorthQueryAuthorizedCompareContext<'a>;
}

impl<S, B> CoupledWriterAuthority<S> for CoupledWriterAdmission<S, B>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
    B::Input: Clone + Send + Sync,
{
    fn request(&self) -> &WorthQueryRequestScope {
        self.admission.publication_request()
    }

    fn authored_stage(&self) -> bool {
        self.idempotency.authored_stage_identity().is_some()
    }

    fn scope(&self) -> EntityId {
        self.admission.scope_entity_id()
    }

    fn take_handler(&mut self) -> Option<ProducerHandlerPreparation> {
        self.admission.graph_work_mut().take_coupled_handler_typed()
    }

    fn authorize(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        coordination: &WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        let proof = self.authorization.authorize_application_commit(
            execution,
            application,
            &self.admission,
            coordination,
        )?;
        proof.govern((), |()| ()).map_err(|((), denial)| denial)
    }

    fn comparison<'a>(
        &'a self,
        comparison: WriterComparison<'a>,
    ) -> WorthQueryAuthorizedCompareContext<'a> {
        WorthQueryAuthorizedCompareContext::from_admission(
            comparison.provider,
            comparison.original_completion,
            &self.admission,
            self.idempotency,
            comparison.product,
            comparison.dispatch_outbox,
            None,
            comparison.terminal,
            comparison.coordination,
        )
    }
}
pub fn register_coupled_application<'run, S, B>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    phase: &'run WorthQueryAdvancementPhase<'_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    attempt: Box<CoupledMutationAttempt<S, B>>,
) -> Result<RegisteredCoupledWriter<'run, S>, WorthQueryApplicationCommitOutcome>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
    B::Input: Clone + Send + Sync,
{
    let source = attempt.source;
    let WorthQueryRunningApplicationCommit {
        coupled_outputs,
        completion_storage,
        admission,
        lease,
        provider_attempt,
        outcome_identity,
        mut authorization,
        idempotency,
        running,
        mutation_run,
        mut attempt_basis,
        workflow_settlement_publication,
        aftermath_causality,
        ..
    } = attempt.commit;
    let original_completion = attempt_basis.take_original_completion();
    let request = admission.publication_request().clone();
    use session_admission::CoupledProviderSessionAdmission as Admission;
    let (session, returned) = match session_admission::admit_coupled_provider_session(
        execution,
        phase,
        running,
        application.runtime.primary_graph_authority(),
        attempt_basis.retained_product().retained_clone(),
        mutation_run,
    ) {
        Admission::Entered { session, returned } => (session, returned),
        Admission::AllocationDenied {
            run,
            cause,
            mutation_run,
        } => {
            let denial = crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::provider_rejected_with_detail(
                worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage::ResourceAdmission,
                format!("coupled provider run retention: {cause:?}"));
            return Err(finish_coupled_registration_failure(
                execution,
                phase,
                application,
                WorthQueryProviderProgressionCompletion {
                    outcome: WorthQueryProviderProgressionOutcome::Denied(denial),
                    cleanup: WorthQueryApplicationMutationCleanupOwner::Unbound(mutation_run),
                },
                run,
                lease,
                workflow_settlement_publication,
                request,
                original_completion,
                completion_storage,
            ));
        }
    };
    let session = match session {
        Ok(session) => session,
        Err(failure) => {
            return Err(finish_coupled_registration_failure(
                execution,
                phase,
                application,
                failure.into_completion(),
                returned.take().expect("closed plan returned actual run"),
                lease,
                workflow_settlement_publication,
                request,
                original_completion,
                completion_storage,
            ))
        }
    };
    let registered = match session.register(
        &mut authorization,
        provider_attempt,
        attempt_basis,
        WorthQueryProviderAttemptRegistrationContext::new(
            &application.runtime.primary_provider,
            &admission,
            idempotency,
            outcome_identity,
            aftermath_causality.as_ref(),
        ),
        execution.allocation_policy(),
    ) {
        Ok(registered) => registered,
        Err(failure) => {
            return Err(finish_coupled_registration_failure(
                execution,
                phase,
                application,
                failure.into_completion(),
                returned
                    .take()
                    .expect("closed registration returned actual run"),
                lease,
                workflow_settlement_publication,
                request,
                original_completion,
                completion_storage,
            ))
        }
    };
    let Some(authorization) = authorization.finish_registration() else {
        let completion = registered.deny(crate::domain_computation::primary_graph::application_attempt::provider_execution::progression_denied(
            worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage::DecisionReadSet));
        return Err(finish_coupled_registration_failure(
            execution,
            phase,
            application,
            completion,
            returned.take().expect("closed session returned actual run"),
            lease,
            workflow_settlement_publication,
            request,
            original_completion,
            completion_storage,
        ));
    };
    let (registered, mutation_run) = registered.into_coupled_parts();
    Ok(RegisteredCoupledWriter {
        source,
        coupled_outputs,
        authority: Box::new(CoupledWriterAdmission::<S, B> {
            admission,
            authorization,
            idempotency,
            marker: std::marker::PhantomData,
        }),
        registered,
        returned,
        cleanup: WorthQueryApplicationMutationCleanupOwner::ProviderBound(mutation_run),
        lease,
        original_completion,
        completion_storage,
    })
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn finish_coupled_registration_failure<S: ApplicationSchema>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    phase: &WorthQueryAdvancementPhase<'_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    completion: WorthQueryProviderProgressionCompletion,
    running: crate::domain_computation::WorthQueryRunningDirectRun,
    lease: WorthQueryApplicationSnapshotLease,
    workflow_settlement_publication: Option<
        crate::domain_computation::primary_graph::application_attempt::provider_execution::phase::prepared::LocalWorkflowSettlementPublication,
    >,
    request: worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    original_completion: crate::domain_computation::primary_graph::provider::OriginalCompletionReceiver,
    completion_storage: super::super::completion_storage::ApplicationCommitCompletionStorage,
) -> WorthQueryApplicationCommitOutcome {
    progressed::finish_coupled_application_commit(
        execution,
        phase,
        application,
        completion_storage.complete(completion.finish(
            lease,
            running,
            workflow_settlement_publication,
            request,
            original_completion,
            ApplicationCommitMode::Publish,
        )),
    )
}

mod inspection;
pub use inspection::{
    inspect_authored_application, inspect_coupled_application, ApprovedCoupledWriter,
    CommitPreparedCoupledWriter, InspectedAuthoredApplication, InspectedCoupledWriter,
};
