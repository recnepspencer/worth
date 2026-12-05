//! Opening a whole-result live subscription: metered commit-aligned subscription
//! open, initial authorized whole-result read, footprint capture, and managed
//! bridge basis admission.

use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::ApplicationQueryParameterSet, application_schema::ApplicationSchema,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;

use worth_query_execution_runtime::facade::ports::{
    ProductBranchLeaseInternalPort as _, ProductRuntimeBranchLifecycleInternalPort as _,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;

use super::super::controls::WorthQueryApplicationLiveControls;
use super::super::lease::validation::open_admission_denial;
use super::super::outcome::WorthQueryApplicationLiveOpenDenial;

use super::WorthQueryApplicationWholeResultLiveLease;
use crate::domain_computation::primary_graph::application_query::admission::prepare_governed_access;

use crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryPendingApplicationQueryGovernance;

use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationProjection;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryAccessContext;

use crate::domain_computation::primary_graph::WorthQueryApplicationEntityIdentity;
use crate::domain_computation::primary_graph::WorthQueryAuthenticatedPrincipal;

struct WholeResultLiveOpenRequest<
    'principal,
    Schema,
    Query,
    Parameters,
    QueryResult,
    Principal,
    PrincipalIdentity,
    Scope,
> {
    query: WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
    principal: &'principal WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
    scope: WorthQueryApplicationEntityIdentity<Schema, Scope>,
    parameters: ApplicationQueryParameterSet<Query>,
    controls: WorthQueryApplicationLiveControls,
    product: crate::basis::WorthQueryProductBranchLease,
    application_basis: super::super::super::resource_lifecycle::WorthQueryApplicationBasisLease,
    pending_governance: Option<WorthQueryPendingApplicationQueryGovernance>,
    producer: Option<
        std::sync::Arc<
            crate::domain_computation::primary_graph::application_output_demand::OriginalSettledProducerObservation,
        >,
    >,
}

impl<'runtime, Schema>
    crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation<'runtime, Schema>
where
    Schema: ApplicationSchema,
{
    #[allow(clippy::too_many_arguments)]
    pub fn open_application_query_live_whole_result<
        'principal,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        query: WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        principal: &'principal WorthQueryAuthenticatedPrincipal<
            Schema,
            Principal,
            PrincipalIdentity,
        >,
        scope: WorthQueryApplicationEntityIdentity<Schema, Scope>,
        parameters: ApplicationQueryParameterSet<Query>,
        controls: WorthQueryApplicationLiveControls,
    ) -> Result<
        WorthQueryApplicationWholeResultLiveLease<
            'runtime,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        WorthQueryApplicationLiveOpenDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
    {
        let producer = self.original_settled_producer().cloned();
        let (application, product, application_basis) = self.into_parts();
        application.open_whole_result_live_with_governance(
            phase,
            WholeResultLiveOpenRequest {
                query,
                principal,
                scope,
                parameters,
                controls,
                product,
                application_basis,
                pending_governance: None,
                producer,
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_governed_application_query_live_whole_result<
        'principal,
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
        query: WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        principal: &'principal WorthQueryAuthenticatedPrincipal<
            Schema,
            Principal,
            PrincipalIdentity,
        >,
        scope: WorthQueryApplicationEntityIdentity<Schema, Scope>,
        capability: crate::domain_computation::authorization::WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
        parameters: ApplicationQueryParameterSet<Query>,
        controls: WorthQueryApplicationLiveControls,
    ) -> Result<
        WorthQueryApplicationWholeResultLiveLease<
            'runtime,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        WorthQueryApplicationLiveOpenDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope>,
    {
        let producer = self.original_settled_producer().cloned();
        let (application, product, application_basis) = self.into_parts();
        let access = WorthQueryApplicationQueryAccessContext::new(principal, &scope);
        let pending =
            prepare_governed_access(application, &query, &access, capability, controls.request())
                .map_err(open_admission_denial)?;
        application.open_whole_result_live_with_governance(
            phase,
            WholeResultLiveOpenRequest {
                query,
                principal,
                scope,
                parameters,
                controls,
                product,
                application_basis,
                pending_governance: Some(pending),
                producer,
            },
        )
    }
}

mod coordination;
