//! Consume original entry preparation before managed progression enters.
use super::super::running::start_application_commit;
use super::*;
impl<Schema: ApplicationSchema, Operation, Input, Scope>
    CurrentCommitProgram<
        '_,
        '_,
        '_,
        Schema,
        WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
    >
{
    #[inline(never)]
    pub(super) fn prepare_managed_application_commit(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        elevation_currentness: Option<WorthQueryElevationCommitCurrentness>,
        aftermath_causality: Option<WorthQueryPendingAftermathCausality>,
        coordination: Option<&crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>>,
        expected_head: Option<&worth_query_execution_contracts::facade::WorthQueryExpectedHead>,
        mode: ApplicationCommitMode,
    ) -> Result<
        super::super::running::completion_storage::PhaseStorage<
            super::super::running::WorthQueryRunningApplicationCommit<
                Schema,
                Operation,
                Input,
                Scope,
            >,
        >,
        WorthQueryApplicationCommitOutcome,
    >
    where
        Input: Clone + Send + Sync + 'static,
    {
        let application = self.application;
        let phase = self.phase;
        let request = WorthQueryApplicationCommitPreparationRequest::new(
            self,
            idempotency,
            elevation_currentness,
            aftermath_causality,
        );
        let request = match coordination {
            Some(held) => request.under_coordination(held),
            None => request,
        };
        let prepared =
            match prepare_application_commit(execution, request.at_expected_head(expected_head)) {
                WorthQueryApplicationCommitPreparation::Ready(prepared) => prepared,
                WorthQueryApplicationCommitPreparation::Terminal(outcome) => return Err(outcome),
            };
        let storage = super::super::running::completion_storage::PhaseStorage::prepare(execution)?;
        let running = start_application_commit(phase, application, prepared, mode)?;
        Ok(storage.fill(running))
    }
}
