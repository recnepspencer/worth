use super::super::super::finish_application_commit;
use super::super::running::progression::progress_application_commit;
use super::*;
use worth_query_execution_attempt::facade::ports::{
    CompleteReadSetInternalPort as _, EffectProgramInternalPort as _,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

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
        let lane = lowered
            .expected_head
            .filter(|_| lowered.coordination.is_none())
            .map(|_| {
                application.primary_provider.application_branch_commit_lane(
                    entry.program.read_set().lease().product().observation(),
                )
            });
        let owned_coordination = lane.as_ref().map(|lane| lane.enter());
        let coordination = lowered.coordination.or(owned_coordination.as_ref());
        let running = match entry.prepare_managed_application_commit(
            execution,
            lowered.idempotency,
            lowered.currentness,
            lowered.pending,
            coordination,
            lowered.expected_head,
            lowered.mode,
        ) {
            Ok(running) => running,
            Err(outcome) => return outcome,
        };
        let progressed = progress_application_commit(
            execution,
            phase,
            application,
            running.consume(),
            allocation_policy,
            coordination,
        );
        drop(owned_coordination);
        finish_application_commit(execution, phase, application, progressed)
    }
}
