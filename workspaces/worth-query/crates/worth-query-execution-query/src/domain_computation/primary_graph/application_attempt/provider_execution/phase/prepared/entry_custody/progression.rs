use super::super::super::finish_application_commit;
use super::super::running::progression::progress_application_commit_with_outer;
use super::*;

impl<Schema: ApplicationSchema, Operation: 'static, Input, Scope>
    CurrentCommitProgram<
        '_,
        '_,
        '_,
        Schema,
        WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
    >
where
    Input: Clone + Send + Sync + 'static,
{
    pub(in crate::domain_computation::primary_graph::application_attempt) fn execute_plan(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        plan: CommitPlan<'_, Schema>,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationCommitOutcome {
        let (entry, lowered) = match self.lower_plan(execution, plan) {
            Ok(lowered) => lowered,
            Err(outcome) => return outcome,
        };
        let application = entry.application;
        let phase = entry.phase;
        let running = match entry.prepare_managed_application_commit(
            execution,
            lowered.idempotency,
            lowered.currentness,
            lowered.pending,
            lowered.coordination,
            lowered.mode,
        ) {
            Ok(running) => running,
            Err(outcome) => return outcome,
        };
        finish_application_commit(
            execution,
            phase,
            application,
            progress_application_commit_with_outer(
                execution,
                phase,
                application,
                lowered.outer,
                running.consume(),
                allocation_policy,
                lowered.coordination,
            ),
        )
    }
}
