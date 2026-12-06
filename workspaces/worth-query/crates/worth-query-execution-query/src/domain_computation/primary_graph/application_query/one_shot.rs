use worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

mod admitted;
pub mod connectivity;
pub mod entity_lineage;
pub use admitted::map_selected_read_stop;
pub use admitted::settle_admitted_read;
pub mod history_capture;
pub use history_capture::WorthQueryApplicationHistoryCaptureResult;
mod correction_disclosure;
mod dependent_pair;
pub use dependent_pair::WorthQueryDependentPairReadContext;
pub mod batch;
pub use batch::WorthQueryApplicationBatchReadDenial;
pub use batch::WorthQueryApplicationBatchResult;

pub use worth_query_execution_lineage::facade::domain_computation::primary_graph::application_query::one_shot::denial;
mod expression_context;
pub mod outcome;
pub mod plan_admission;
use plan_admission::admit_request;
use plan_admission::validate_authentication_lifetime;
use plan_admission::validate_basis_lifetime;
use plan_admission::validate_one_shot_plan;
pub mod pair_plans;
mod result;
pub use pair_plans::WorthQueryDerivedPairReadPlans;

use denial::authorization_denial;
pub use denial::denial;
pub use denial::retain_reconstruction_result;
pub use denial::WorthQueryApplicationOneShotDenial;
pub use denial::WorthQueryApplicationOneShotDenialKind;

use super::authorized_read::execute_authorized_read;
use super::authorized_read::refresh_governed_authorization;
use super::authorized_read::SelectedAuthorizationCurrentnessStop;
use super::authorized_read::SelectedAuthorizedReadStop;
use super::authorized_read::WorthQueryAuthorizedApplicationReadDenial;
use super::read_execution::persistent_names::observe_persistent_names;
use super::read_execution::read_bounded_root_rows;
use super::read_execution::OneShotReadWorkObservation;
use super::read_execution::WorthQueryApplicationReadExecutionDenialKind;
use super::WorthQueryAdmittedApplicationQueryControls;
use super::WorthQueryAdmittedApplicationQueryPlan;
use super::WorthQueryApplicationProjection;
use super::WorthQueryApplicationQueryAccessReceipt;
use crate::domain_computation::primary_graph::WorthQueryAuthenticatedPrincipal;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use outcome::finalize_one_shot;

/// The complete result of a one-shot query read: projected rows, the observed
/// sources and result set, and the access receipt.
///
/// The observed sources can later be bound as a mutation's source expectation.
pub struct WorthQueryApplicationOneShotResult<Query, QueryResult> {
    rows: Vec<QueryResult>,
    observed_sources: Vec<super::WorthQueryObservedSource<Query>>,
    result_set_observation: super::WorthQueryObservedResultSet<Query>,
    request_affinity: super::admitted_result::WorthQueryApplicationQueryRequestAffinity,
    receipt: WorthQueryApplicationQueryAccessReceipt,
    window_progress: Option<super::root_window::WorthQueryApplicationRootWindowProgress>,
    row_projected_bytes: Vec<usize>,
}

pub use worth_query_execution_lineage::facade::primary_graph::application_query::one_shot::WorthQueryAdmittedOneShotStop;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn execute_application_query_one_shot<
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
    ) -> Result<
        WorthQueryApplicationOneShotResult<Query, QueryResult>,
        WorthQueryApplicationOneShotDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
    {
        let request = match execution_request_for(phase, &self.product_runtime) {
            Ok(request) => request,
            Err(_) => return Err(authorization_denial(worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial::new(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignPhase), "phase-custody"), plan.query.name())),
        };
        let execution = &request;
        self.execute_application_query_one_shot_with_request(execution, plan)
    }

    pub fn execute_application_query_one_shot_with_request<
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
    ) -> Result<
        WorthQueryApplicationOneShotResult<Query, QueryResult>,
        WorthQueryApplicationOneShotDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
    {
        self.execute_application_query_one_shot_core(execution, plan, None)
    }

    fn execute_application_query_one_shot_core<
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
        spent: Option<&OneShotReadWorkObservation<'_>>,
    ) -> Result<
        WorthQueryApplicationOneShotResult<Query, QueryResult>,
        WorthQueryApplicationOneShotDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
    {
        validate_one_shot_plan(execution, self, &plan)?;
        refresh_governed_authorization(execution, self, &mut plan)
            .map_err(|read| map_authorized_read_denial(read, plan.query.name()))?;

        let scope_pin = plan.scope_read.take().and_then(Option::take);
        let (raw, authorization_work, read_proof) =
            super::authorized_read::execute_authorized_read_with_access(
                execution,
                self,
                &plan,
                move |runtime, graph, security, plan| {
                    use super::read_execution::{
                        read_bounded_plan_rows, read_plan::ReadPlan, ReadInterruption,
                    };
                    let audience = self
                        .admit_row_audience(execution, runtime, security, plan)
                        .map_err(WorthQueryAuthorizedApplicationReadDenial::Authorization)?;
                    let mut raw = read_bounded_plan_rows(
                        runtime,
                        execution,
                        graph,
                        &ReadPlan::of(plan).with_row_audience(audience.as_ref()),
                        spent,
                        ReadInterruption::Query(plan.controls.request_scope()),
                        scope_pin,
                    )
                    .map_err(WorthQueryAuthorizedApplicationReadDenial::Read)?;
                    if QueryResult::NAME_REQUIREMENT.reads_names() {
                        observe_persistent_names(
                            runtime,
                            execution,
                            plan,
                            &mut raw,
                            QueryResult::NAME_REQUIREMENT.reads_groups(),
                        );
                    }
                    Ok(raw)
                },
            )
            .map_err(|read| map_authorized_read_denial(read, plan.query.name()))?;
        finalize_one_shot(execution, self, plan, raw, authorization_work, read_proof)
    }
}

pub fn map_authorized_read_denial(
    denial_value: WorthQueryAuthorizedApplicationReadDenial,
    query: &str,
) -> WorthQueryApplicationOneShotDenial {
    let (kind, subject) = match denial_value {
        WorthQueryAuthorizedApplicationReadDenial::StalePrincipal => (
            WorthQueryApplicationOneShotDenialKind::StalePrincipal,
            query.to_string(),
        ),
        WorthQueryAuthorizedApplicationReadDenial::ScopeFreshness(cause) => {
            return denial::scope_freshness_denial(cause, query);
        }
        WorthQueryAuthorizedApplicationReadDenial::Authorization(denial) => {
            return authorization_denial(denial, query);
        }
        WorthQueryAuthorizedApplicationReadDenial::Read(read) => {
            let kind = match read.kind() {
                WorthQueryApplicationReadExecutionDenialKind::Content(cause) => {
                    WorthQueryApplicationOneShotDenialKind::Content(cause)
                }
                WorthQueryApplicationReadExecutionDenialKind::ExecutionRequest(kind) => {
                    WorthQueryApplicationOneShotDenialKind::ExecutionRequest(kind)
                }
                WorthQueryApplicationReadExecutionDenialKind::Cancelled => {
                    WorthQueryApplicationOneShotDenialKind::Cancelled
                }
                WorthQueryApplicationReadExecutionDenialKind::DeadlineExceeded => {
                    WorthQueryApplicationOneShotDenialKind::DeadlineExceeded
                }
                WorthQueryApplicationReadExecutionDenialKind::PredicateIndexUnavailable => {
                    WorthQueryApplicationOneShotDenialKind::PredicateIndexUnavailable
                }
                WorthQueryApplicationReadExecutionDenialKind::ResultLimitExceeded => {
                    WorthQueryApplicationOneShotDenialKind::ResultLimitExceeded
                }
                WorthQueryApplicationReadExecutionDenialKind::CardinalityMismatch => {
                    WorthQueryApplicationOneShotDenialKind::CardinalityMismatch
                }
                WorthQueryApplicationReadExecutionDenialKind::ProjectionUnavailable => {
                    WorthQueryApplicationOneShotDenialKind::ProjectionUnavailable
                }
                WorthQueryApplicationReadExecutionDenialKind::ResultBufferLimitExceeded => {
                    WorthQueryApplicationOneShotDenialKind::ResultBufferLimitExceeded
                }
                WorthQueryApplicationReadExecutionDenialKind::TargetIdentityIndexUnavailable
                | WorthQueryApplicationReadExecutionDenialKind::TargetIdentityLookupOverflow
                | WorthQueryApplicationReadExecutionDenialKind::TargetIdentityNotFound => {
                    WorthQueryApplicationOneShotDenialKind::ProjectionUnavailable
                }
                WorthQueryApplicationReadExecutionDenialKind::WorkLimitExceeded => {
                    WorthQueryApplicationOneShotDenialKind::WorkLimitExceeded
                }
                WorthQueryApplicationReadExecutionDenialKind::TraversalUnavailable
                | WorthQueryApplicationReadExecutionDenialKind::ContinuationIndexUnavailable
                | WorthQueryApplicationReadExecutionDenialKind::ContinuationBoundaryRejected
                | WorthQueryApplicationReadExecutionDenialKind::ContinuationGenerationChanged
                | WorthQueryApplicationReadExecutionDenialKind::ContinuationPageWidthInvalid => {
                    WorthQueryApplicationOneShotDenialKind::TraversalUnavailable
                }
            };
            return denial(kind, query, read.into_subject());
        }
        WorthQueryAuthorizedApplicationReadDenial::Session => (
            WorthQueryApplicationOneShotDenialKind::ForeignPlan,
            query.to_string(),
        ),
    };
    denial(kind, query, subject)
}

mod court_doors_for_test {
    use super::*;

    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema,
    {
        #[doc(hidden)]
        pub fn execute_application_query_one_shot_with_request_for_test<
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
        ) -> Result<
            WorthQueryApplicationOneShotResult<Query, QueryResult>,
            WorthQueryApplicationOneShotDenial,
        >
        where
            QueryResult: WorthQueryApplicationProjection<Schema, Query>,
        {
            Self::execute_application_query_one_shot_with_request::<
                Query,
                Parameters,
                QueryResult,
                Principal,
                PrincipalIdentity,
                Scope,
            >(self, execution, plan)
        }
    }
}
