//! Thin forwarding shims for `application_contribution` methods onto `worth-query-execution-query`.

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_contribution_producer_demand_progression_admission_retained_observation {
    use crate::domain_computation::primary_graph::WorthQueryApplicationOutputDemandSource;
    use crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation;
    use crate::domain_computation::execution_runtime::WorthQueryOutputDemandLimits;
    use worth_query_installation::facade::ApplicationSchema;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::producer::demand::FamilySourceQuery;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::producer::demand::FamilySourceValue;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::producer::demand::WorthQueryAdmittedOutputDemand;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::producer::demand::WorthQueryOutputDemandDenial;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::producer::demand::WorthQueryProducerOutputFamily;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema + 'static,
    {
        pub fn admit_output_demand_at<Family>(
            &self,
            phase: &crate::domain_computation::primary_graph::WorthQueryAdvancementPhase<'_>,
            source_result: WorthQueryApplicationOutputDemandSource<
                FamilySourceQuery<Schema, Family>,
                FamilySourceValue<Schema, Family>,
            >,
            limits: WorthQueryOutputDemandLimits,
            observation: &WorthQueryApplicationReadObservation,
        ) -> Result<WorthQueryAdmittedOutputDemand<Schema, Family>, WorthQueryOutputDemandDenial>
        where
            Family: WorthQueryProducerOutputFamily<Schema>,
        {
            self.inner
                .admit_output_demand_at::<Family>(phase, source_result, limits, observation)
        }
    }
}

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_contribution_producer_demand_progression_admission_source_custody {
    use crate::equality_type_id::EqualityTypeId as TypeId;
    use worth_query_installation::facade::ApplicationSchema;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::producer::demand::WorthQueryOutputDemandDenial;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema + 'static,
    {
        pub fn discard_prepared_required_output_source(
            &self,
            prepared: crate::domain_computation::primary_graph::WorthQueryPreparedRequiredOutputSource,
        ) {
            self.inner.discard_prepared_required_output_source(prepared)
        }
    }
}

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_application_contribution_request_execution_advancement_installed_opening {
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::request_execution::advancement::WorthQueryAdvancementDenial;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::request_execution::advancement::WorthQueryAdvancementPhase;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::request_execution::advancement::WorthQueryBootstrapAdvancementPhase;
    use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::request_execution::advancement::WorthQueryForeignAdvancementPhase;
    use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
    use worth_query_installation::facade::ApplicationSchema;
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        pub fn with_host_advancement<R>(
            &self,
            body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
        ) -> Result<R, WorthQueryAdvancementDenial> {
            self.inner.with_host_advancement::<R>(body)
        }
        pub fn with_funded_host_advancement<R>(
            &self,
            allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
            body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
        ) -> Result<R, WorthQueryAdvancementDenial> {
            self.inner
                .with_funded_host_advancement::<R>(allocation_policy, body)
        }
        pub fn with_execution_request_advancement<R>(
            &self,
            execution: worth_execution::ExecutionRequest<'_, '_>,
            body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
        ) -> Result<R, WorthQueryAdvancementDenial> {
            self.inner
                .with_execution_request_advancement::<R>(execution, body)
        }
        pub fn with_scoped_execution_request_advancement<R>(
            &self,
            execution: worth_execution::ExecutionRequest<'_, '_>,
            policy: worth_foundational::ExecutionRequestPolicy,
            request: &WorthQueryRequestScope,
            body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
        ) -> Result<R, WorthQueryAdvancementDenial> {
            self.inner
                .with_scoped_execution_request_advancement::<R>(execution, policy, request, body)
        }
        pub fn with_application_execution_request<R>(
            &self,
            execution: worth_execution::ExecutionRequest<'_, '_>,
            request: &WorthQueryRequestScope,
            retain_returned_outcome: bool,
            body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
        ) -> Result<R, WorthQueryAdvancementDenial> {
            self.inner.with_application_execution_request(execution, request, retain_returned_outcome, body)
        }
        pub fn with_bootstrap_handed_off_advancement<R>(
            &self,
            bootstrap: &WorthQueryBootstrapAdvancementPhase<'_>,
            retain_returned_outcome: bool,
            body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
        ) -> Result<R, WorthQueryAdvancementDenial> {
            self.inner.with_bootstrap_handed_off_advancement::<R>(
                bootstrap,
                retain_returned_outcome,
                body,
            )
        }
        pub fn with_funded_application_advancement<R>(
            &self,
            request: &WorthQueryRequestScope,
            allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
            body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
        ) -> Result<R, WorthQueryAdvancementDenial> {
            self.inner
                .with_funded_application_advancement::<R>(request, allocation_policy, body)
        }
        pub fn with_application_completion<R>(
            &self,
            request: &WorthQueryRequestScope,
            body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
        ) -> Result<R, WorthQueryAdvancementDenial> {
            self.inner.with_application_completion(request, body)
        }

        pub fn with_funded_application_completion<R>(
            &self,
            request: &WorthQueryRequestScope,
            allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
            body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
        ) -> Result<R, WorthQueryAdvancementDenial> {
            self.inner
                .with_funded_application_completion::<R>(request, allocation_policy, body)
        }
        pub fn validate_application_advancement(
            &self,
            phase: &WorthQueryAdvancementPhase<'_>,
        ) -> Result<(), WorthQueryForeignAdvancementPhase> {
            self.inner.validate_application_advancement(phase)
        }
        pub fn with_application_advancement<R>(
            &self,
            request: &WorthQueryRequestScope,
            body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
        ) -> Result<R, WorthQueryAdvancementDenial> {
            self.inner.with_application_advancement::<R>(request, body)
        }
    }
}
