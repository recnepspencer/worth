use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::ApplicationQueryParameterSet,
};
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_query_installation::facade::{ApplicationSchema, WorthQueryInstalledApplicationQuery};

use super::WorthQuerySelectedProductOperation;
use crate::domain_computation::primary_graph::{
    WorthQueryAdmittedApplicationQueryPlan, WorthQueryApplicationQueryAccessContext,
    WorthQueryApplicationQueryAdmissionDenial, WorthQueryApplicationQueryAdmissionDenialKind,
    WorthQueryApplicationQueryControls, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_execution_lineage::facade::primary_graph::request_context::WorthQueryProductQueryControls;

impl<'runtime, Schema: ApplicationSchema> WorthQuerySelectedProductOperation<'runtime, Schema> {
    /// A recorded coordinate can select a basis whose disposable indexes a
    /// checkpoint reopen reclaimed. The explicit retained door reconstructs
    /// the installed indexes its read selects; a current read never does.
    pub fn recover_retained_read_indexes<
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        retained: &WorthQuerySelectedProductOperation<'runtime, Schema>,
        query: &WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        access: &WorthQueryApplicationQueryAccessContext<
            '_,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
    ) -> Result<(), WorthQueryApplicationQueryAdmissionDenial> {
        self.validate_retained_occurrence(retained, query.name())?;
        let Some(graph) = self.application().runtime.primary_graph() else {
            return Ok(());
        };
        crate::domain_computation::primary_graph::application_query::basis::recover_recorded_query_indexes(
            execution,
            graph,
            query,
            access.scope().identity_index_id(),
            retained.product().relational_basis(),
        )
    }

    pub fn retained_query_controls(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        retained: WorthQuerySelectedProductOperation<'runtime, Schema>,
        query_name: &str,
        controls: WorthQueryProductQueryControls<'runtime>,
    ) -> Result<
        (
            &'runtime WorthQueryPrimaryGraphApplicationRuntime<Schema>,
            WorthQueryApplicationQueryControls<'runtime, Schema>,
        ),
        WorthQueryApplicationQueryAdmissionDenial,
    > {
        self.validate_retained_occurrence(&retained, query_name)?;
        let security = self
            .application()
            .runtime
            .product_runtime
            .security_observation_for(execution, self.product())
            .map_err(|stop| super::selection_denial(stop, query_name))?;
        let (application, _current_security, _) = self.into_parts();
        let producer = retained.original_settled_producer().cloned();
        let (_, product, application_basis) = retained.into_parts();
        Ok((
            application,
            WorthQueryApplicationQueryControls::retained_product_one_shot(
                security,
                product,
                application_basis,
                controls.maximum_results(),
                controls.request(),
            )
            .with_original_settled_producer(producer),
        ))
    }

    /// Admit the same application and World occurrence for scalar and batch reads.
    pub fn validate_retained_occurrence(
        &self,
        retained: &Self,
        query_name: &str,
    ) -> Result<(), WorthQueryApplicationQueryAdmissionDenial> {
        let current = self.product().observation();
        let original = retained.product().observation();
        if !std::ptr::eq(self.application(), retained.application())
            || current.branch_identity() != original.branch_identity()
            || current.lifecycle_incarnation() != original.lifecycle_incarnation()
        {
            return Err(foreign_basis(query_name));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn admit_retained_governed_application_query<
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
        Capability,
        Operation,
        Input,
    >(
        self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        retained: WorthQuerySelectedProductOperation<'runtime, Schema>,
        query: &'runtime WorthQueryInstalledApplicationQuery<
            Schema,
            Query,
            Parameters,
            QueryResult,
            Scope,
        >,
        access: &WorthQueryApplicationQueryAccessContext<
            'runtime,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        capability: crate::domain_computation::authorization::WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
        parameters: ApplicationQueryParameterSet<Query>,
        controls: WorthQueryProductQueryControls<'runtime>,
    ) -> Result<
        WorthQueryAdmittedApplicationQueryPlan<
            'runtime,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        WorthQueryApplicationQueryAdmissionDenial,
    >
    where
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope>,
    {
        let request = match execution_request_for(phase, &self.application().runtime.product_runtime) {
            Ok(request) => request,
            Err(_) => return Err(crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenial::new(crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenialKind::Authorization(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignPhase)), query.name())),
        };
        let execution = &request;
        self.recover_retained_read_indexes(execution, &retained, query, access)?;
        let (application, controls) =
            self.retained_query_controls(execution, retained, query.name(), controls)?;
        application.admit_governed_application_query(
            execution, query, access, capability, parameters, controls,
        )
    }
}

fn foreign_basis(query_name: &str) -> WorthQueryApplicationQueryAdmissionDenial {
    WorthQueryApplicationQueryAdmissionDenial::new(
        WorthQueryApplicationQueryAdmissionDenialKind::ForeignBasis,
        query_name,
    )
}

mod court_doors_for_test {
    use super::*;

    impl<'runtime, Schema: ApplicationSchema> WorthQuerySelectedProductOperation<'runtime, Schema> {
        #[doc(hidden)]
        pub fn retained_query_controls_for_test(
            self,
            execution: &worth_execution::ExecutionRequest<'_, '_>,
            retained: WorthQuerySelectedProductOperation<'runtime, Schema>,
            query_name: &str,
            controls: WorthQueryProductQueryControls<'runtime>,
        ) -> Result<
            (
                &'runtime WorthQueryPrimaryGraphApplicationRuntime<Schema>,
                WorthQueryApplicationQueryControls<'runtime, Schema>,
            ),
            WorthQueryApplicationQueryAdmissionDenial,
        > {
            Self::retained_query_controls(self, execution, retained, query_name, controls)
        }
    }
}
