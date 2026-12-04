//! One nominal mutation admission retains its real registered session through inspection.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::provider_execution::phase::prepared::running::progression::registered::RegisteredProviderAttemptRuntimeExt as _;
use crate::domain_computation::WorthQueryInvariantExecutionFailure;
use crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial;
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage;
pub struct InspectedRegistration<'run, S> {
    pub custody: CoupledWriterCustody<S>,
    pub inspection: crate::domain_computation::WorthQueryStagedProviderCandidate<'run>,
    pub source: Option<crate::domain_computation::primary_graph::application_query::AppliedSourcePublication>,
    pub coupled_outputs: crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemands,
}
pub fn inspect_registered<'run, S>(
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
) -> Result<InspectedRegistration<'run, S>, WorthQueryApplicationCommitOutcome>
where
    S: ApplicationSchema,
{
    let RegisteredCoupledWriter {
        source,
        coupled_outputs,
        authority,
        registered,
        returned,
        cleanup,
        lease,
        original_completion,
        completion_storage,
    } = registered;
    let request = authority.request().clone();
    let inspected = registered.inspect_coupled(
        execution,
        &application.runtime.primary_provider,
        &request,
        candidate,
        own_outputs,
        execution.allocation_policy(),
    );
    let (inspection, dispatch_outbox) = match inspected {
        Ok(inspected) => inspected,
        Err(outcome) => {
            let outcome = match outcome {
                WorthQueryProviderProgressionOutcome::Stale(stale)
                    if authority.authored_stage() =>
                {
                    // Inspection already compared at the stage's exact basis on
                    // the applied prefix. A mismatch is support lost inside this edit.
                    let failure = WorthQueryInvariantExecutionFailure::coupled_read_support(
                        authority.scope(),
                        None,
                        format!(
                            "the applied prefix does not support {} of the authored stage's decision facts",
                            stale.stale_fact_count(),
                        ),
                    );
                    WorthQueryProviderProgressionOutcome::Denied(
                        WorthQueryApplicationCommitDenial::invariant_execution_denied(
                            WorthQueryApplicationCommitDenialStage::InvariantExecution,
                            failure,
                        ),
                    )
                }
                outcome => outcome,
            };
            drop(authority);
            return Err(progressed::finish_coupled_application_commit(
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
                        .expect("closed inspection returned its actual run"),
                    cleanup,
                    request,
                }),
            ));
        }
    };
    Ok(InspectedRegistration {
        source,
        coupled_outputs,
        inspection,
        custody: CoupledWriterCustody {
            completion: None,
            authority,
            dispatch_outbox,
            returned,
            cleanup,
            lease,
            request,
            original_completion,
            completion_storage,
            own_outputs: None,
        },
    })
}
