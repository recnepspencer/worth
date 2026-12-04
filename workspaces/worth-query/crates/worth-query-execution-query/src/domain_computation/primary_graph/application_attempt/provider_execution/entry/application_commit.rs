use super::super::super::CommitPlan;
use super::*;
use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn compare_and_commit<Operation: 'static, Input, Scope>(
        &self,
        program: WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
        plan: CommitPlan<'_, Schema>,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationCommitOutcome
    where
        Input: Clone + Send + Sync + 'static,
    {
        if let Err(outcome) = self.require_program_incarnation(&program) {
            return outcome;
        }
        if let Some(advancement) = plan.advancement {
            let entry =
                match self.validate_commit_program_in_advancement(advancement.phase, program) {
                    Ok(entry) => entry,
                    Err(outcome) => return outcome,
                };
            let execution = match advancement.execution {
                Some(execution) => execution,
                None => {
                    match execution_request_for(advancement.phase, &self.runtime.product_runtime) {
                        Ok(execution) => execution,
                        Err(cause) => {
                            return WorthQueryAdvancementDenial::from(cause).into_commit_outcome()
                        }
                    }
                }
            };
            return entry.execute_plan(&execution, plan, allocation_policy);
        }
        let entry = match self.validate_commit_program(program) {
            Ok(entry) => entry,
            Err(outcome) => return outcome,
        };
        let request = entry.request_scope().clone();
        match self.with_funded_application_advancement(&request, allocation_policy, |phase| {
            let entry = match entry.in_advancement(&phase) {
                Ok(entry) => entry,
                Err(outcome) => return outcome,
            };
            let execution = match execution_request_for(&phase, &self.runtime.product_runtime) {
                Ok(execution) => execution,
                Err(cause) => {
                    return WorthQueryAdvancementDenial::from(cause).into_commit_outcome()
                }
            };
            entry.execute_plan(&execution, plan, allocation_policy)
        }) {
            Ok(outcome) => outcome,
            Err(denial) => denial.into_commit_outcome(),
        }
    }
}
