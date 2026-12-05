use super::*;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;

pub fn settle_admitted_read<Query, QueryResult>(
    spent: &OneShotReadWorkObservation,
    result: Result<
        super::outcome::CompletedOneShotRead<Query, QueryResult>,
        WorthQueryApplicationOneShotDenial,
    >,
) -> Result<super::outcome::CompletedOneShotRead<Query, QueryResult>, WorthQueryAdmittedOneShotStop>
{
    if let Ok(read) = &result {
        let read_work = spent
            .read()
            .ok_or(WorthQueryAdmittedOneShotStop::WorkCounterOverflow)?;
        if read.read.receipt().work().total_work_units() != read_work {
            return Err(WorthQueryAdmittedOneShotStop::WorkAccountingMismatch);
        }
    }
    match result {
        Ok(read) => Ok(read),
        Err(stop) => Err(WorthQueryAdmittedOneShotStop::Execution(stop)),
    }
}

pub fn map_selected_read_stop(
    stop: SelectedAuthorizedReadStop,
    query: &str,
) -> WorthQueryAdmittedOneShotStop {
    let kind = match stop {
        SelectedAuthorizedReadStop::Currentness(SelectedAuthorizationCurrentnessStop::Admission(stop)) => return WorthQueryAdmittedOneShotStop::Admission(stop),

        SelectedAuthorizedReadStop::Currentness(SelectedAuthorizationCurrentnessStop::Execution(cause)) => {
use crate::domain_computation::WorthQueryProviderSessionControlStopKind as Control;
            match crate::facade::primary_graph::relational_execution_kind(cause, None) {
                Ok(kind) => WorthQueryApplicationOneShotDenialKind::ExecutionRequest(kind),
                Err(Control::Cancelled) => WorthQueryApplicationOneShotDenialKind::Cancelled,
                Err(Control::TimedOut) => WorthQueryApplicationOneShotDenialKind::DeadlineExceeded,
            }
        }
        SelectedAuthorizedReadStop::Security(
            crate::domain_computation::primary_graph::product_operation::SelectedPermissionSecurityStop,
        ) | SelectedAuthorizedReadStop::StaleSecurity => {
            WorthQueryApplicationOneShotDenialKind::Authorization(
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::StaleAuthorization),
            )
        }
        SelectedAuthorizedReadStop::Currentness(
            SelectedAuthorizationCurrentnessStop::StaleIssuedAccess
            | SelectedAuthorizationCurrentnessStop::StaleDecision
            | SelectedAuthorizationCurrentnessStop::UnsupportedGovernance,
        ) => WorthQueryApplicationOneShotDenialKind::Authorization(
            worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::StaleAuthorization),
        ),
        SelectedAuthorizedReadStop::Currentness(
            SelectedAuthorizationCurrentnessStop::Interrupted(
                WorthQueryRequestInterruption::Cancelled,
            ),
        ) => WorthQueryApplicationOneShotDenialKind::Cancelled,
        SelectedAuthorizedReadStop::Currentness(
            SelectedAuthorizationCurrentnessStop::Interrupted(
                WorthQueryRequestInterruption::DeadlineExceeded,
            ),
        ) => WorthQueryApplicationOneShotDenialKind::DeadlineExceeded,
        SelectedAuthorizedReadStop::Session => WorthQueryApplicationOneShotDenialKind::ForeignPlan,
        SelectedAuthorizedReadStop::Read(denial) => {
            return WorthQueryAdmittedOneShotStop::Execution(map_authorized_read_denial(
                WorthQueryAuthorizedApplicationReadDenial::Read(denial), query,
            ));
        }
    };
    WorthQueryAdmittedOneShotStop::Execution(denial(kind, query, query))
}

mod coordination;
