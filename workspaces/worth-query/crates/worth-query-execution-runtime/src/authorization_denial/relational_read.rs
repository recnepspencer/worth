//! Request refusals at authorization's Relational read boundary.
use super::{
    WorthQueryOperationAuthorizationDenial, WorthQueryOperationAuthorizationDenialKind as Kind,
};
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
pub fn denial(
    cause: worth_relational::facade::transactions::RelationalExecutionDenialCause,
    subject: &str,
) -> WorthQueryOperationAuthorizationDenial {
    use worth_query_execution_contracts::facade::WorthQueryProviderSessionControlStopKind as Control;
    let kind = match worth_query_execution_contracts::facade::relational_execution_kind(cause, None) {
        Ok(kind) => Kind::Stopped(Ok(kind)),
        Err(Control::Cancelled) => Kind::Stopped(Err(
            worth_query_execution_contracts::facade::WorthQueryProviderSessionControlStopKind::Cancelled,
        )),
        Err(Control::TimedOut) => Kind::Stopped(Err(
            worth_query_execution_contracts::facade::WorthQueryProviderSessionControlStopKind::TimedOut,
        )),
    };
    WorthQueryOperationAuthorizationDenial::new(kind, subject)
}

pub fn principal_currentness(
    denied: worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenial,
) -> Kind {
    use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenialKind as Principal;
    match denied.kind() {
        Principal::Stopped(stop) => Kind::Stopped(stop),
        Principal::Refused(_) => Kind::Refused(AuthorizationRefusal::StalePrincipal),
    }
}

pub fn kernel_stop_kind(stop: worth_execution::MapKernelStop) -> Kind {
    use worth_execution::MapKernelStop as Stop;
    use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;
    let cause = match stop {
        Stop::Cancelled => Cause::Cancelled,
        Stop::DeadlineElapsed => Cause::DeadlineElapsed,
        Stop::WorkCeiling => Cause::WorkExhausted,
        Stop::WorkCounterOverflow => Cause::WorkCounterOverflow,
        Stop::AccountingUnavailable => Cause::AccountingUnavailable,
        Stop::NestedStopped => Cause::NestedStopped,
    };
    denial(cause, "authorization request").kind()
}
