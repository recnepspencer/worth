//! Thin forwarding shims for `application_runtime` methods onto `worth-query-execution-query`.

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_runtime_recovery_custody {
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
    use worth_query_execution_runtime::facade::WorthQueryRecoveryHandleDenial as Denial;
    use worth_query_installation::facade::ApplicationSchema;
    impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        pub fn maintain_recovery_claims(
            &self,
            phase: &WorthQueryAdvancementPhase<'_>,
        ) -> Result<(), Denial> {
            self.inner.maintain_recovery_claims(phase)
        }
    }
}

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_runtime_recovery_custody_completion {
    use crate::domain_computation::application_aftermath::WorthQueryRecoveryHandle;
    use crate::domain_computation::application_aftermath::WorthQueryRecoveryHandleBinding;
    use crate::domain_computation::application_aftermath::WorthQueryRecoveryTransitionDenial;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    use crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation;
    use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
    use worth_query_installation::facade::ApplicationSchema;
    impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        pub fn settle_recorded_recovery_completion<Operation, Input, Scope>(
            &self,
            phase: &WorthQueryAdvancementPhase<'_>,
            handle: WorthQueryRecoveryHandle,
            admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        ) -> Result<WorthQueryRecoveryHandleBinding, WorthQueryRecoveryTransitionDenial> {
            self.inner
                .settle_recorded_recovery_completion::<Operation, Input, Scope>(
                    phase, handle, admission,
                )
        }
    }
}
