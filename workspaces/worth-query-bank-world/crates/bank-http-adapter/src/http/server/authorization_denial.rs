//! One instruction per authorization cause, shared by every route.
//!
//! A query, a mutation request, an estate operation and a recovery all refuse
//! with the same authorization kinds, so each kind names the one action that
//! can succeed wherever it arises. A lapse of the request itself is cleared by
//! repeating it or signing in again, never by a permission change.

use bank_server::WorthQueryOperationAuthorizationDenialKind;

use super::super::protocol::{
    BankHttpDenial, BankHttpDenialKind as Kind, BankHttpNextAction as Next,
};

pub(super) fn authorization_denial(
    kind: WorthQueryOperationAuthorizationDenialKind,
) -> BankHttpDenial {
    use worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind as Refusal;
    use WorthQueryOperationAuthorizationDenialKind as Authorization;
    match kind {
        Authorization::Stopped(Ok(cause)) => execution_request_denial(cause),
        Authorization::Refused(Refusal::ExpiredAuthentication) => {
            BankHttpDenial::new(Kind::Unauthenticated, Next::Authenticate)
        }
        Authorization::Refused(Refusal::ProductSecurityBasis(_)) => {
            BankHttpDenial::new(Kind::PermissionDenied, Next::None)
        }
        _ => super::operator_denial::denial(&kind),
    }
}

// Typed Query request causes retain the authorization read's HTTP rule.
fn execution_request_denial(
    kind: worth_query_host::facade::primary_graph::WorthQueryProviderSessionDenialKind,
) -> BankHttpDenial {
    use worth_query_host::facade::application_contribution::WorthQueryManagedComputationResourceDenial as Resource;
    use worth_query_host::facade::primary_graph::WorthQueryProviderSessionDenialKind as Session;
    match kind {
        Session::Content(cause) => super::relational_execution_denial::denial(
            worth_query_host::facade::primary_graph::RelationalExecutionDenialCause::Content(cause),
        ),
        Session::ContentInconsistency => {
            BankHttpDenial::new(Kind::InternalDenied, Next::ContactOperator)
        }
        Session::ExecutionResource {
            denial:
                Resource::WorkExhausted
                | Resource::MemoryLimit { .. }
                | Resource::WorkerLimit
                | Resource::PolicyMemoryLimit
                | Resource::WorkLimit
                | Resource::ResultCapacityExceeded
                | Resource::ScratchCapacityExceeded,
            ..
        } => BankHttpDenial::new(Kind::ResourceExhausted, Next::NarrowRequest),
        kind @ (Session::OutputCorrespondenceMismatch { .. }
        | Session::ProjectionContract { .. }
        | Session::HistoricalVisibility { .. }
        | Session::StorageUnavailable(_)
        | Session::ExecutionResource {
            denial:
                Resource::WorkCounterOverflow
                | Resource::AccountingUnavailable
                | Resource::RetainedBytesExhausted
                | Resource::CapacityOverflow
                | Resource::NativeAllocationRefused { .. }
                | Resource::ChargedBytesOverflow
                | Resource::NestedLeaseMisuse
                | Resource::NestedAdvancementOpening
                | Resource::ForeignAdmissionClock
                | Resource::ForeignAdvancementPhase
                | Resource::NoActiveExecutionScope
                | Resource::EquivalenceContractUnavailable,
            ..
        }
        | Session::ExecutionWorkerPanicked { .. }
        | Session::ExecutionUncheckedCustomKernel { .. }
        | Session::ExecutionIdentitiesNotCanonical { .. }
        | Session::ExecutionNestedPatternStopped { .. }
        | Session::RetentionIdentityExhausted
        | Session::SnapshotIdentityExhausted
        | Session::CandidateIdentityExhausted
        | Session::IndexGenerationIdentityExhausted
        | Session::StaleIncarnation
        | Session::ForeignOperationAttempt
        | Session::ForeignExecutionBasis
        | Session::ForeignGraphAuthority
        | Session::UndeclaredOperationScope
        | Session::ResourceEnvelopeMismatch
        | Session::ProviderIdentityMismatch
        | Session::SessionProtocolUnsupported
        | Session::ProviderPanicked
        | Session::TokenNotMintedForPlan
        | Session::EmptyPhysicalSessionIdentity
        | Session::SessionIdentityExhausted
        | Session::ActiveSnapshotCapacityExhausted { .. }
        | Session::RetentionCapacityExhausted
        | Session::IndexMaintenanceBudgetExceeded
        | Session::AllocationDenied
        | Session::ProviderRejected
        | Session::RelationalPreEffect(_)) => {
            super::mutation_application::pending_execution_denial(kind)
        }
    }
}

#[cfg(test)]
#[path = "authorization_denial/instruction_tests.rs"]
mod instruction_tests;
