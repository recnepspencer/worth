//! Pure conversion from Relational execution denial causes to Query denial kinds.

use crate::computation_denial::WorthQueryManagedComputationResourceDenial as Resource;
use crate::execution_denial::{provider_resource_kind, request_execution_kind};
use crate::provider_session_denial_kind::{
    WorthQueryProviderSessionControlStopKind as Control,
    WorthQueryProviderSessionDenialKind as Kind,
};
use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;

/// The only conversion from Relational execution causes to Query denial kinds.
pub fn relational_execution_kind(
    cause: Cause,
    partition_identity: Option<u64>,
) -> Result<Kind, Control> {
    let resource = |denial| provider_resource_kind(denial, partition_identity);
    let kind = match cause {
        Cause::ProjectionContract(denial) => Kind::ProjectionContract {
            denial,
            partition_identity,
        },
        Cause::HistoricalVisibility(denial) => Kind::HistoricalVisibility {
            denial,
            partition_identity,
        },
        Cause::StorageUnavailable(failure) => Kind::StorageUnavailable(failure),
        Cause::ContentInconsistency => Kind::ContentInconsistency,
        Cause::Content(cause) => Kind::Content(cause),
        Cause::ResultCapacityExceeded => resource(Resource::ResultCapacityExceeded),
        Cause::ScratchCapacityExceeded => resource(Resource::ScratchCapacityExceeded),
        Cause::AllocationFailed => Kind::AllocationDenied,
        Cause::UncheckedCustomKernel => Kind::ExecutionUncheckedCustomKernel { partition_identity },
        Cause::ExpectedIdentitiesNotCanonical => {
            Kind::ExecutionIdentitiesNotCanonical { partition_identity }
        }
        Cause::MemoryOverflow => resource(Resource::CapacityOverflow),
        Cause::WorkerLimitExceedsParent
        | Cause::MemoryLimitExceedsParent
        | Cause::WorkLimitExceedsParent
        | Cause::PolicyMemoryExhausted { .. }
        | Cause::ProcessMemoryExhausted { .. }
        | Cause::DeclaredMemoryExhausted { .. }
        | Cause::ChargedBytesOverflow
        | Cause::UnrelatedNestedLease
        | Cause::NoActiveExecutionScope
        | Cause::EquivalenceContractUnavailable
        | Cause::Cancelled
        | Cause::DeadlineElapsed
        | Cause::WorkCounterOverflow
        | Cause::AccountingUnavailable
        | Cause::WorkExhausted
        | Cause::NestedStopped
        | Cause::WorkerFailed => {
            return request_execution_kind(
                cause
                    .as_request_denial()
                    .expect("Relational classified the request denial"),
                partition_identity,
            );
        }
    };
    Ok(kind)
}

/// Reports the native execution refusal with the calling boundary's code and summary.
pub fn relational_execution_report(
    cause: Cause,
    code: worth_execution::report::ReportCode,
    summary: &'static str,
) -> worth_query_admission::integration::denial_report::DenialDescription {
    use worth_query_admission::integration::denial_report::DenialDescription;

    if let Some(request) = cause.as_request_denial() {
        return DenialDescription::from_cause(code, summary, &request);
    }

    match relational_execution_kind(cause, None) {
        Ok(kind) => DenialDescription::from_cause(code, summary, &kind),
        Err(stop) => DenialDescription::from_cause(code, summary, &stop),
    }
}

/// Query reads retain native resource and control causes through this same conversion.
pub fn query_read_execution_kind(
    stop: &worth_relational::facade::runtime::QueryReadExecutionStop,
) -> Result<
    Option<crate::provider_session_denial_kind::WorthQueryProviderSessionDenialKind>,
    crate::provider_session_denial_kind::WorthQueryProviderSessionControlStopKind,
> {
    let Some(denial) = stop.execution_denial() else {
        return Ok(None);
    };
    crate::relational_commit_denial::commit_execution_kind(denial).map(Some)
}
