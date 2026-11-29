//! Verify retained whole-result facts against the exact delivered publication.
use super::footprint::WholeResultFootprintStatus;
use super::*;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationProjection;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;

impl<Schema, Query, Parameters, QueryResult, Principal, PrincipalIdentity, Scope>
    WorthQueryApplicationWholeResultLiveLease<
        '_,
        Schema,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >
where
    Schema: ApplicationSchema,
    QueryResult: WorthQueryApplicationProjection<Schema, Query>,
{
    pub(super) fn verify_batch_footprint(
        &mut self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
        product: &crate::basis::WorthQueryProductObservationLease,
        request: &WorthQueryRequestScope,
        envelope: Option<&worth_relational::facade::history::CanonicalCommitEnvelope>,
    ) -> Result<
        WholeResultFootprintStatus,
        WorthQueryApplicationWholeResultLiveOutcome<Query, QueryResult>,
    > {
        let basis = runtime
            .retain_product_application_basis(execution, product.observation())
            .map_err(|cause| self.handle_basis_admission_denial(cause))?;
        let status = {
            let Some(footprint) = self.footprint.as_ref() else {
                let _ = basis.release();
                return Err(WorthQueryApplicationWholeResultLiveOutcome::Closed);
            };
            runtime
                .runtime
                .primary_provider
                .graph_ref()
                .with_runtime(execution, |relational| {
                    footprint.verify_at_snapshot(
                        execution,
                        relational,
                        basis.snapshot_handle(),
                        request,
                        envelope,
                    )
                })
        };
        let released = basis.release().released();
        if !released {
            return Err(
                self.terminate_outcome(WorthQueryApplicationWholeResultLiveOutcome::Unavailable)
            );
        }
        status.map_err(|stop| self.handle_footprint_stop(stop))
    }
}
