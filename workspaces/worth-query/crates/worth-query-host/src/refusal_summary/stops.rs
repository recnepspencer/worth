//! Shared nested stops: request work, provider sessions, authorization,
//! projection, native execution and World catalog refusals.
//!
//! Cancellation and deadlines become `Interrupted`, storage and content faults
//! `Storage`, panics and foreign or misused authority `Internal`, and only real
//! policy or disclosure refusals `PermissionDenied`.
use worth_execution::{MapKernelStop as Kernel, WorkCeilingDenial};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationProjectionDenialKind as Projection,
    WorthQueryOperationAuthorizationDenialKind as Authorization,
    WorthQueryOperationAuthorizationRefusalKind as Policy,
    WorthQueryPrincipalResolutionDenialKind as Principal,
    WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal,
    WorthQueryProviderSessionControlStopKind as Control,
    WorthQueryProviderSessionDenialKind as Session, WorthQueryValueDecodeDenial as Decode,
};
use worth_relational::facade::content::RelationalContentDenial;
use worth_relational::facade::durability::RelationalDurableMediumStop as Medium;
use worth_relational::facade::transactions::RelationalExecutionDenialCause as Native;
use worth_runtime_world::facade::CompositeHistoryCatalogDenial as Catalog;

use super::request::{
    BUSY, CAPACITY, INTERNAL, MISSING_ITEM, PERMISSION, RULE_REFUSED, SESSION_EXPIRED, STORAGE,
    TIMED_OUT, TOO_LARGE_TO_SAVE,
};
use super::summary::WorthQueryRefusalSummary as Summary;

pub(super) fn kernel(stop: &Kernel) -> Summary {
    match stop {
        Kernel::NestedStopped | Kernel::AccountingUnavailable => INTERNAL.with_report(stop),
        _ => Summary::from_denial(stop),
    }
}

pub(super) fn work(cause: &WorkCeilingDenial) -> Summary {
    match cause {
        WorkCeilingDenial::Admission(_) => CAPACITY.with_report(cause),
        WorkCeilingDenial::Stopped(stop) => kernel(stop).with_report(cause),
        WorkCeilingDenial::Panicked => Summary::from_denial(cause),
    }
}

pub(super) fn catalog(cause: &Catalog) -> Summary {
    use worth_execution::report::{DenialClass, Reportable};
    match cause.denial_class() {
        DenialClass::Cancelled
        | DenialClass::DeadlineElapsed
        | DenialClass::Exhausted
        | DenialClass::Conflict => Summary::from_denial(cause),
        _ => STORAGE.with_report(cause),
    }
}

pub(super) fn native(cause: &Native) -> Summary {
    match cause {
        Native::Content(_) => STORAGE.with_report(cause),
        Native::ContentInconsistency | Native::StorageUnavailable(_) => STORAGE.with_report(cause),
        Native::HistoricalVisibility(_) => BUSY.with_report(cause),
        Native::AccountingUnavailable
        | Native::UnrelatedNestedLease
        | Native::NoActiveExecutionScope
        | Native::EquivalenceContractUnavailable
        | Native::ProjectionContract(_)
        | Native::NestedStopped
        | Native::UncheckedCustomKernel
        | Native::ExpectedIdentitiesNotCanonical => INTERNAL.with_report(cause),
        Native::WorkerLimitExceedsParent
        | Native::MemoryLimitExceedsParent
        | Native::WorkLimitExceedsParent
        | Native::AllocationFailed => CAPACITY.with_report(cause),
        _ => Summary::from_denial(cause),
    }
}

/// A durable medium that took nothing. Nothing was saved, so only the size of
/// the change itself is the user's to correct.
pub(super) fn durable_medium(stop: &Medium) -> Summary {
    match stop {
        Medium::EntryTooLarge { .. } => TOO_LARGE_TO_SAVE,
        Medium::CapacityExhausted => CAPACITY,
        Medium::Busy => BUSY,
        Medium::DeadlineElapsed => TIMED_OUT,
        Medium::Request(cause) => native(cause),
        _ => STORAGE,
    }
}

pub(super) fn content(cause: &RelationalContentDenial) -> Summary {
    match cause {
        RelationalContentDenial::Execution(cause) => native(cause),
        _ => STORAGE.with_report(cause),
    }
}

pub(super) fn session(kind: &Session) -> Summary {
    match kind {
        Session::ContentInconsistency | Session::Content(_) | Session::StorageUnavailable(_) => {
            STORAGE
        }
        Session::HistoricalVisibility { .. } | Session::StaleIncarnation => BUSY,
        Session::ExecutionResource { .. } | Session::AllocationDenied => CAPACITY,
        // Keep developer faults off the user authorization path.
        _ => {
            return match worth_execution::report::Reportable::denial_class(kind) {
                worth_execution::report::DenialClass::Exhausted => Summary::from_denial(kind),
                _ => INTERNAL.with_report(kind),
            }
        }
    }
    .with_report(kind)
}

pub(super) fn stopped(stop: &Result<Session, Control>) -> Summary {
    match stop {
        Err(cause) => Summary::from_denial(cause),
        Ok(kind) => session(kind),
    }
}

pub(super) fn authorization(kind: &Authorization) -> Summary {
    let Authorization::Refused(refusal) = kind else {
        let Authorization::Stopped(stop) = kind else {
            unreachable!()
        };
        return stopped(stop).with_report(kind);
    };
    match refusal {
        Policy::ExpiredAuthentication => SESSION_EXPIRED,
        Policy::StaleScope => MISSING_ITEM,
        Policy::MutationPreconditionRejected => RULE_REFUSED,
        Policy::AdmissionIdentityExhausted
        | Policy::ActiveSnapshotCapacityExhausted { .. }
        | Policy::SnapshotIdentityExhausted
        | Policy::RetentionCapacityExhausted
        | Policy::RetentionIdentityExhausted => CAPACITY,
        Policy::ElevationAuditUnavailable => Summary::with_message(
            super::summary::WorthQueryRefusalCategory::Unavailable,
            "Emergency access is unavailable because its audit entry could not be saved.",
        ),
        Policy::ProductSecurityBasis(_) => BUSY,
        Policy::ForeignPhase
        | Policy::ForeignRuntime
        | Policy::StaleIncarnation
        | Policy::InputNotAdmitted
        | Policy::PolicyNotInstalled
        | Policy::ScopeMismatch => INTERNAL,
        _ => return Summary::from_denial(kind),
    }
    .with_report(kind)
}

/// An expired proof is the session's stale credential, never a missing grant.
pub(super) fn principal_resolution(kind: Principal) -> Summary {
    match kind {
        Principal::Stopped(stop) => stopped(&stop),
        Principal::Refused(PrincipalRefusal::ExpiredAuthentication) => SESSION_EXPIRED,
        Principal::Refused(_) => PERMISSION,
    }
}

pub(super) fn projection(kind: &Projection) -> Summary {
    match kind {
        Projection::ValueDecode(cause) => decode(cause),
        Projection::DomainProjectionRejected => RULE_REFUSED,
        Projection::PersistentNameMissing | Projection::PersistentNameKindMismatch => STORAGE,
        _ => return Summary::from_denial(kind),
    }
    .with_report(kind)
}

pub(super) fn decode(cause: &Decode) -> Summary {
    match cause {
        Decode::Checkpoint(stop) => kernel(stop),
        Decode::Scope(cause) => work(cause),
        Decode::Memory(_)
        | Decode::Reservation(_)
        | Decode::AccountingOverflow
        | Decode::ContentProjectionWorkExceeded
        | Decode::ContentProjectionWorkOverflow => CAPACITY,
        Decode::Content(cause) => content(cause),
        Decode::CodecRejected
        | Decode::RequiredContentFieldAbsent
        | Decode::ContentBasisUnavailable => STORAGE,
        Decode::BindingContractMismatch => INTERNAL,
    }
    .with_report(cause)
}
