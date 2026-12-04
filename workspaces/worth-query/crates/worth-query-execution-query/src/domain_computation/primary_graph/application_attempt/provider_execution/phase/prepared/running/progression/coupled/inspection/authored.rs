//! An authored stage retains its mutation session, never producer publication custody.
use super::*;
pub struct InspectedAuthoredApplication<'run, S> {
    pub writer: InspectedCoupledWriter<'run, S>,
    pub batch: worth_relational::facade::transactions::WorkerIntentBatch,
    pub content: worth_relational::facade::content::RelationalContentAttachments,
    pub roles: Vec<worth_relational::facade::mvcc::RequiredOutputRoleTarget>,
    /// The stage's lowered output names, composed by coupled assembly.
    pub naming: Option<worth_relational::facade::lineage::CommitNamingPlan>,
    pub demands: crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemands,
}
pub fn inspect_authored_application<'run, S>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    phase: &WorthQueryAdvancementPhase<'_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    registered: RegisteredCoupledWriter<'run, S>,
    candidate: &worth_relational::facade::runtime::RelationalPinnedRead<
        worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
    >,
) -> Result<InspectedAuthoredApplication<'run, S>, WorthQueryApplicationCommitOutcome>
where
    S: ApplicationSchema,
{
    let registration::InspectedRegistration {
        custody,
        inspection,
        source,
        coupled_outputs,
    } = registration::inspect_registered::<S>(
        execution,
        phase,
        application,
        registered,
        candidate,
        None,
    )?;
    let commands = if source.is_none() && custody.authority.authored_stage() {
        application
            .runtime
            .primary_provider
            .authored_stage_commands(inspection.provider_session_view())
    } else {
        Err(crate::domain_computation::WorthQueryInvariantExecutionFailure::missing_coupled_settlement(custody.authority.scope()))
    };
    match commands {
        Ok((batch, content, roles, naming)) => Ok(InspectedAuthoredApplication {
            writer: InspectedCoupledWriter {
                custody,
                inspection,
            },
            batch,
            content,
            roles,
            naming,
            demands: coupled_outputs,
        }),
        Err(cause) => {
            inspection.discard();
            let denial = crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::invariant_execution_denied(
                worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage::InvariantExecution, cause,
            );
            Err(custody.finish(
                execution,
                phase,
                application,
                WorthQueryProviderProgressionOutcome::Denied(denial),
            ))
        }
    }
}
