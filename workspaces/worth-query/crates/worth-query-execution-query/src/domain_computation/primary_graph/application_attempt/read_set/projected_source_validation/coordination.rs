use worth_query_execution_attempt::facade::primary_graph::application_attempt::read_set::source_facts::compare_source_facts;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema: worth_query_installation::facade::ApplicationSchema>
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>
{
    pub fn validate_projected_source_facts<Operation, Input, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        admission
            .validate_current_authority()
            .map_err(WorthQueryApplicationAttemptDenial::request_authority_lost)?;
        use crate::domain_computation::provider_session::ManagedGraphWorkSessionPrimaryExt;
        let lease = admission
            .graph_work()
            .mutation_lease_typed()
            .ok_or_else(|| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::CurrentAuthorityDenied,
                    admission.operation(),
                )
            })?;
        compare_source_facts(execution, admission, lease)
    }
}
