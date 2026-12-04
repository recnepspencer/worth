use crate::equality_type_id::EqualityTypeId as TypeId;
use std::marker::PhantomData;

use worth_query_declaration::facade::application_program::ApplicationProgramDefinition;
use worth_query_installation::facade::ApplicationSchema;

use super::WorthQueryProgramApplicationRuntime;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationCommitDenial, WorthQueryApplicationIdempotencyBinding,
};
use worth_query_execution_attempt::facade::primary_graph::application_attempt::governance_materialization::{
    GovernanceLifecycleKind, GovernanceLifecycleProgram,
};
use worth_query_execution_query::facade::primary_graph::application_attempt::provider_execution::phase::prepared::entry_custody::governance::GovernanceCommitEntrance;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

/// Exact installed-program membership, admitted before specialized preparation.
pub struct WorthQueryAdmittedProgramOperation<'a, Schema, Program, Operation> {
    pub(in crate::domain_computation::primary_graph) runtime:
        &'a WorthQueryProgramApplicationRuntime<Schema, Program>,
    operation: PhantomData<fn() -> Operation>,
}

impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
{
    pub fn admit_program_operation<Operation: 'static>(
        &self,
    ) -> Result<
        WorthQueryAdmittedProgramOperation<'_, Schema, Program, Operation>,
        WorthQueryApplicationCommitDenial,
    > {
        // This token names an operation, not a mutation binding. It cannot
        // distinguish an ordinary sibling from a guarded one at commit time.
        if self
            .backing
            .runtime()
            .operation_requires_workflow_authority::<Operation>()
        {
            return Err(WorthQueryApplicationCommitDenial::workflow_authority_required());
        }
        let operation = TypeId::of::<Operation>();
        let required_output_source = self.backing.program.actions().iter().any(|action| {
            TypeId::from(action.operation_type()) == operation
                && action.mutation_binding_type().is_some_and(|binding| {
                    self.backing
                        .initial
                        .output_source_bindings
                        .contains(&TypeId::from(binding))
                })
        });
        if !self.backing.program.contains_operation_type::<Operation>()
            || required_output_source
            || self
                .backing
                .runtime()
                .inner
                .installed_conditionals
                .contains_operation::<Operation>()
        {
            return Err(WorthQueryApplicationCommitDenial::application_program_required());
        }
        Ok(WorthQueryAdmittedProgramOperation {
            runtime: self,
            operation: PhantomData,
        })
    }
}

impl<Schema, Program, Operation> WorthQueryAdmittedProgramOperation<'_, Schema, Program, Operation>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
{
    pub fn compare_and_commit_governance<K: GovernanceLifecycleKind, Input, Scope>(
        self,
        program: GovernanceLifecycleProgram<K, Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> K::Outcome
    where
        Operation: 'static,
        Input: Clone + Send + Sync + 'static,
    {
        self.runtime
            .backing
            .runtime()
            .inner
            .compare_and_commit_governance(
                program,
                idempotency,
                GovernanceCommitEntrance::Installed,
            )
    }

    #[doc(hidden)]
    pub fn compare_and_commit_governance_in_advancement<K: GovernanceLifecycleKind, Input, Scope>(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        program: GovernanceLifecycleProgram<K, Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> K::Outcome
    where
        Operation: 'static,
        Input: Clone + Send + Sync + 'static,
    {
        self.runtime
            .backing
            .runtime()
            .inner
            .commit_installed_governance_in_advancement(phase, program, idempotency)
    }
}
