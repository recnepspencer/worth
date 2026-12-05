use worth_execution::ExecutionRequest;

/// Upper-layer runtime port for `WorthQueryProviderCommitAuthorization::authorize_application_commit`.
pub trait CommitAuthorizationRuntimePort<Schema>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
{
    fn authorize_with_commit_basis<'serialization, 'admission, Operation, Input, Scope>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        approval_authority: Option<
            &crate::domain_computation::authorization::WorthQueryWorkflowApprovalAuthorityBasis,
        >,
        commit_basis: &crate::domain_computation::authorization::WorthQueryCommitAuthorizationBasis,
        admission: &'admission crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation<
            Schema,
            Operation,
            Input,
            Scope,
        >,
        serialization: &'serialization crate::domain_computation::primary_graph::WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<
        crate::domain_computation::authorization::WorthQueryApplicationCommitAuthorization<
            'serialization,
            'admission,
            Schema,
            Operation,
            Input,
            Scope,
        >,
        worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial,
    >;
}
