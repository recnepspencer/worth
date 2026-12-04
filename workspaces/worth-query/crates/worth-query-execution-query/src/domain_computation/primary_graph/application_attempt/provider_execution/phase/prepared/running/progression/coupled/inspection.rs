//! A registered writer stages its own application effects.
use super::*;
use crate::domain_computation::primary_graph::WorthQueryApplicationProducerBinding;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
mod authored;
mod authorization;
mod preparation;
mod registration;
pub use authored::{inspect_authored_application, InspectedAuthoredApplication};
pub use preparation::CommitPreparedCoupledWriter;

struct CoupledWriterCustody<S> {
    completion:
        Option<crate::domain_computation::primary_graph::output_lineage::CoupledOutputCompletion>,
    authority: Box<dyn CoupledWriterAuthority<S>>,
    dispatch_outbox:
        Option<crate::domain_computation::application_aftermath::WorthQueryDispatchOutboxRecord>,
    returned: crate::domain_computation::provider_session::ReturnedProviderDirectRun,
    cleanup: WorthQueryApplicationMutationCleanupOwner,
    lease: WorthQueryApplicationSnapshotLease,
    request: worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    original_completion:
        crate::domain_computation::primary_graph::provider::OriginalCompletionReceiver,
    completion_storage: super::super::super::completion_storage::ApplicationCommitCompletionStorage,
    /// A successor round's own-output view (§1.5), for its commit recompare.
    own_outputs: Option<
        worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
    >,
}
pub struct InspectedCoupledWriter<'run, S> {
    custody: CoupledWriterCustody<S>,
    inspection: crate::domain_computation::WorthQueryStagedProviderCandidate<'run>,
}
pub struct ApprovedCoupledWriter<'run, S> {
    custody: CoupledWriterCustody<S>,
    candidate: crate::domain_computation::WorthQueryValidatedProviderCandidate<'run>,
}

pub fn inspect_coupled_application<'run, S, B>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    phase: &WorthQueryAdvancementPhase<'_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    registered: RegisteredCoupledWriter<'run, S>,
    candidate: &worth_relational::facade::runtime::RelationalPinnedRead<
        worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
    >,
    own_outputs: Option<
        &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
    >,
    predecessor: Option<worth_relational::facade::mvcc::RelationalRequiredOutputPublication>,
) -> Result<
    (
        InspectedCoupledWriter<'run, S>,
        worth_relational::facade::mvcc::RelationalCoupledProducerPosture,
        worth_relational::facade::transactions::WorkerIntentBatch,
        worth_relational::facade::content::RelationalContentAttachments,
        Option<worth_relational::facade::lineage::CommitNamingPlan>,
    ),
    WorthQueryApplicationCommitOutcome,
>
where
    S: ApplicationSchema,
    B: WorthQueryApplicationProducerBinding<S>,
{
    use crate::domain_computation::primary_graph::WorthQueryProducerOutputFamily;
    let registration::InspectedRegistration {
        source,
        coupled_outputs: _,
        inspection,
        mut custody,
    } = registration::inspect_registered::<S>(
        execution,
        phase,
        application,
        registered,
        candidate,
        own_outputs,
    )?;
    let source = source.expect("a genuine producer retains its source publication");
    custody.own_outputs = own_outputs.cloned();
    let Some(handler) = custody.authority.take_handler() else {
        inspection.discard();
        let outcome = crate::domain_computation::primary_graph::application_attempt::provider_execution::progression_denied(
            worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage::DecisionReadSet,
        );
        return Err(custody.finish(execution, phase, application, outcome));
    };
    let commands = application
        .runtime
        .primary_provider
        .retain_coupled_preparation(
            execution,
            inspection.provider_session_view(),
            source,
            handler,
        )
        .and_then(|completion| {
            application
                .runtime
                .primary_provider
                .coupled_writer_commands(
                    execution,
                    custody.lease.product().relational_basis(),
                    inspection.provider_session_view(),
                    B::IDENTITY,
                    B::OutputFamily::IDENTITY,
                    predecessor,
                )
                .map(|commands| (commands, completion))
        });
    let (commands, completion) = match commands {
        Ok(commands) => commands,
        Err(cause) => {
            inspection.discard();
            let outcome = WorthQueryProviderProgressionOutcome::Denied(
                crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::invariant_execution_denied(
                    worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage::InvariantExecution, cause));
            return Err(custody.finish(execution, phase, application, outcome));
        }
    };
    custody.completion = Some(completion);
    Ok((
        InspectedCoupledWriter {
            custody,
            inspection,
        },
        commands.publication,
        commands.batch,
        commands.content,
        commands.naming,
    ))
}

impl<'run, S: ApplicationSchema> InspectedCoupledWriter<'run, S> {
    pub fn session(&self) -> crate::domain_computation::WorthQueryProviderSessionView<'_> {
        self.inspection.provider_session_view()
    }
    pub fn approve(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    ) -> Result<ApprovedCoupledWriter<'run, S>, WorthQueryApplicationCommitOutcome> {
        let Self {
            custody,
            inspection,
        } = self;
        match super::super::invariant::bind_validated_candidate(
            &application.runtime.primary_provider,
            inspection,
            &custody.request,
        ) {
            Ok(candidate) => Ok(ApprovedCoupledWriter { custody, candidate }),
            Err(outcome) => Err(custody.finish(execution, phase, application, outcome)),
        }
    }
    pub fn abort(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    ) -> WorthQueryApplicationCommitOutcome {
        self.inspection.discard();
        self.custody.finish(
            execution,
            phase,
            application,
            WorthQueryProviderProgressionOutcome::Aborted,
        )
    }
}

impl<S: ApplicationSchema> CoupledWriterCustody<S> {
    fn finish(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        outcome: WorthQueryProviderProgressionOutcome,
    ) -> WorthQueryApplicationCommitOutcome {
        let Self {
            own_outputs: _,
            completion: _,
            authority,
            dispatch_outbox: _,
            returned,
            cleanup,
            lease,
            request,
            original_completion,
            completion_storage,
        } = self;
        drop(authority);
        progressed::finish_coupled_application_commit(
            execution,
            phase,
            application,
            completion_storage.complete(WorthQueryProgressedApplicationCommit {
                mode: ApplicationCommitMode::Publish,
                original_completion,
                outcome,
                workflow_settlement_publication: None,
                lease,
                running: returned
                    .take()
                    .expect("closed coupled protocol returns actual run"),
                cleanup,
                request,
            }),
        )
    }
}
