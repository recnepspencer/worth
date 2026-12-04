//! Thin forwarding shims for `application_attempt` methods onto `worth-query-execution-query`.

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_attempt_provider_execution_capability_revocation {
    use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
    use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
    use worth_query_installation::facade::ApplicationSchema;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitOutcome;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryApplicationIdempotencyBinding;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryCapabilityRevocationProgram;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema,
    {
        pub fn compare_and_commit_capability_revocation<Operation, Input, Scope>(
            &self,
            program: WorthQueryCapabilityRevocationProgram<Schema, Operation, Input, Scope>,
            idempotency: WorthQueryApplicationIdempotencyBinding,
        ) -> WorthQueryApplicationCommitOutcome
        where
            Operation: 'static,
            Input: Clone + Send + Sync + 'static,
        {
            self.inner
                .compare_and_commit_capability_revocation::<Operation, Input, Scope>(
                    program,
                    idempotency,
                )
        }
    }
}

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_attempt_provider_execution_delegation_activation {
    use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
    use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
    use worth_query_installation::facade::ApplicationSchema;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitOutcome;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryApplicationIdempotencyBinding;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::WorthQueryDelegationActivationProgram;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema,
    {
        pub fn compare_and_commit_capability_delegation<Operation, Input, Scope>(
            &self,
            program: WorthQueryDelegationActivationProgram<Schema, Operation, Input, Scope>,
            idempotency: WorthQueryApplicationIdempotencyBinding,
        ) -> WorthQueryApplicationCommitOutcome
        where
            Operation: 'static,
            Input: Clone + Send + Sync + 'static,
        {
            self.inner
                .compare_and_commit_capability_delegation::<Operation, Input, Scope>(
                    program,
                    idempotency,
                )
        }
    }
}

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_attempt_provider_execution_external_dispatch {
    use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::provider_execution::external_dispatch::*;
    use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
    use std::sync::Arc;
    use worth_query_installation::facade::ApplicationSchema;
    use crate::domain_computation::application_aftermath::WorthQueryExternalEffectTransport;
    use crate::domain_computation::application_aftermath::WorthQueryPerformedExternalRedispatch;
    use crate::domain_computation::application_aftermath::WorthQueryRecoveryEffectAuthority;
    use crate::domain_computation::application_aftermath::WorthQueryRecoveryHandle;
    use crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema,
    {
        pub fn install_external_effect_transport(
            &self,
            transport: Arc<dyn WorthQueryExternalEffectTransport>,
        ) -> Result<(), WorthQueryExternalTransportInstallationDenial> {
            self.inner.install_external_effect_transport(transport)
        }
        pub fn has_external_effect_transport(&self) -> bool {
            self.inner.has_external_effect_transport()
        }
        pub fn redispatch_admitted_external_effect<Operation, Input, Scope>(
            &self,
            phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
            handle: &WorthQueryRecoveryHandle,
            authority: &WorthQueryRecoveryEffectAuthority,
            admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        ) -> Result<WorthQueryPerformedExternalRedispatch, WorthQueryExternalRedispatchDenial>
        {
            self.inner
                .redispatch_admitted_external_effect::<Operation, Input, Scope>(
                    phase, handle, authority, admission,
                )
        }
    }
}
