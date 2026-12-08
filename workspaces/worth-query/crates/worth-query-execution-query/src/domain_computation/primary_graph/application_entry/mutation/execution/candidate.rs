//! One candidate construction tail for ordinary decisions and native body continuations.
use super::*;
use crate::domain_computation::primary_graph::{
    application_attempt::WorthQueryProjectedApplicationMutation,
    WorthQueryCompleteApplicationReadSet,
};
use worth_query_execution_attempt::facade::ports::EffectProgramBuilderAuthoringInternalPort as _;
use worth_query_execution_attempt::facade::ports::EffectProgramMethodsInternalPort as _;
use {
    crate::domain_computation::primary_graph::handler::{CandidateWriter, OperationHandler},
    worth_query_execution_lineage::facade::handler_outcome::HandlerFailure,
};

pub fn build_handler_candidate<Schema, Binding>(
    reads: WorthQueryCompleteApplicationReadSet<
        Schema,
        Binding::Operation,
        Binding::Input,
        <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        WorthQueryProjectedApplicationMutation,
    >,
    handler: &dyn OperationHandler<Schema, Binding>,
    identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
    decision: Binding::Decision,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    issue_savepoint_partition: Option<
        &dyn Fn() -> Option<worth_relational::facade::identity::PartitionId>,
    >,
    value_bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
    secret_custody: Option<(
        worth_foundational::facade::HomeIdentity,
        &std::sync::Arc<dyn worth_foundational::facade::KeyManagementProvider>,
    )>,
    blob_staging: Option<worth_runtime_world::facade::AttemptBlobStaging>,
) -> Result<
    HandlerResult<WorthQueryCompletedMutationCandidate<Schema, Binding>, Binding::Denial>,
    MutationHandlerExecutionDenial,
>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
{
    let mut candidate = reads.begin_effect_program();
    candidate.install_attempt_blob_staging(blob_staging);
    candidate
        .prepare_output_contract::<Binding>()
        .map_err(MutationHandlerExecutionDenial::Attempt)?;
    let built = {
        let mut writer = CandidateWriter::<Schema, Binding>::new(
            &mut candidate,
            *execution,
            issue_savepoint_partition,
            value_bindings,
            secret_custody,
        );
        handler.build_candidate(identities.mutation_input(), decision, &mut writer)
    };
    match built {
        Ok(result) => candidate
            .finish()
            .and_then(|program| {
                Ok(HandlerResult::Completed(
                    WorthQueryCompletedMutationCandidate::new(
                        program.bind_mutation_handler_input(identities, execution)?,
                        result,
                    ),
                ))
            })
            .map_err(MutationHandlerExecutionDenial::Attempt),
        Err(HandlerFailure::Domain(denial)) => Ok(HandlerResult::DomainDenied(denial)),
        Err(HandlerFailure::Execution(denial)) => {
            Err(MutationHandlerExecutionDenial::Handler(denial))
        }
        Err(HandlerFailure::Interrupted(crate::domain_computation::primary_graph::handler::HandlerInterruption::Cancelled)) => {
            Ok(HandlerResult::Cancelled)
        }
        Err(HandlerFailure::Interrupted(crate::domain_computation::primary_graph::handler::HandlerInterruption::DeadlineExceeded)) => {
            Ok(HandlerResult::DeadlineExceeded)
        }
    }
}
