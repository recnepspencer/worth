use super::super::{
    WorthQueryApplicationQueryBatchAdmission, WorthQueryApplicationQueryBatchResourceDenial,
};
use super::*;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

pub mod result;
pub use result::WorthQueryApplicationBatchResult;

pub use worth_query_execution_lineage::facade::primary_graph::application_query::one_shot::WorthQueryApplicationBatchReadDenial;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Executes an ordinary installed plan under one shared read/custody loan.
    /// Both ordinary index postures and historical authorization remain intact.
    /// The returned claim keeps the admitted result-row envelope charged while
    /// the caller privately stages its result. Preparation and authorization
    /// keep their existing per-item protections, outside this read-work loan.
    /// Each admission consumes one finite slot, including a failed attempt;
    /// retained admission carries its slot so execution does not debit it twice.
    pub fn execute_application_query_one_shot_in_batch<
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        plan: WorthQueryAdmittedApplicationQueryPlan<
            '_,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        batch: &WorthQueryApplicationQueryBatchAdmission,
    ) -> Result<
        WorthQueryApplicationBatchResult<Query, QueryResult>,
        WorthQueryApplicationBatchReadDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
    {
        let request = match execution_request_for(phase, &self.runtime.product_runtime) {
            Ok(request) => request,
            Err(_) => return Err(WorthQueryApplicationBatchReadDenial::Execution(authorization_denial(worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial::new(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignPhase), "phase-custody"), plan.query.name()))),
        };
        let execution = &request;
        self.execute_application_query_one_shot_in_batch_with_request(execution, plan, batch)
    }

    pub fn execute_application_query_one_shot_in_batch_with_request<
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        plan: WorthQueryAdmittedApplicationQueryPlan<
            '_,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        batch: &WorthQueryApplicationQueryBatchAdmission,
    ) -> Result<
        WorthQueryApplicationBatchResult<Query, QueryResult>,
        WorthQueryApplicationBatchReadDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
    {
        self.execute_application_query_one_shot_in_batch_metered(execution, plan, batch, None)
    }

    pub fn execute_application_query_one_shot_in_batch_metered<
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        mut plan: WorthQueryAdmittedApplicationQueryPlan<
            '_,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        batch: &WorthQueryApplicationQueryBatchAdmission,
        charge: Option<
            &dyn Fn(
                usize,
                &str,
            ) -> Result<
                (),
                super::super::read_execution::WorthQueryApplicationReadExecutionDenial,
            >,
        >,
    ) -> Result<
        WorthQueryApplicationBatchResult<Query, QueryResult>,
        WorthQueryApplicationBatchReadDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
    {
        use WorthQueryApplicationBatchReadDenial::{Execution, Resource};
        let item = match plan.planned_batch_item.take() {
            Some(item) if !item.belongs_to(batch) => {
                return Err(Resource(
                    WorthQueryApplicationQueryBatchResourceDenial::ForeignPlan,
                ))
            }
            Some(item) => item,
            None => batch
                .take_planned_read(
                    plan.runtime_authority.as_u64(),
                    plan.query.binding_identity(),
                    plan.query.identity(),
                    plan.controls.maximum_result_count().get(),
                )
                .map_err(Resource)?
                .expect("a registered read consumes one slot"),
        };
        let spent = match charge {
            Some(charge) => OneShotReadWorkObservation::with_charge(charge),
            None => OneShotReadWorkObservation::new(),
        };
        self.execute_application_query_one_shot_core(execution, plan, Some(&spent))
            .map(|result| WorthQueryApplicationBatchResult::issued(result, item))
            .map_err(Execution)
    }
}
