use bank_server::{
    BankApplicationQueryDenial, WorthQueryApplicationOneShotDenialKind,
    WorthQueryApplicationProjectionDenialKind, WorthQueryApplicationQueryAdmissionDenialKind,
    WorthQueryApplicationQueryParameterDenialKind, WorthQueryOutputDemandDenialKind,
};

use super::authorization_denial::authorization_denial;

use worth_query_host::facade::primary_graph::{
    WorthQueryEntityResolutionDenial as Entity, WorthQueryEntityResolutionDenialKind as Resolve,
    WorthQueryEntityResolutionRefusalKind as Refused,
};

use super::super::protocol::{
    BankHttpDenial, BankHttpDenialKind as Kind, BankHttpNextAction as Next,
};

pub(super) fn query_denial(denial: BankApplicationQueryDenial) -> BankHttpDenial {
    match denial {
        BankApplicationQueryDenial::ExecutionRequest(cause) => {
            super::advancement_denial::advancement(cause)
        }
        BankApplicationQueryDenial::InputPreparation(_)
        | BankApplicationQueryDenial::RequestMode
        | BankApplicationQueryDenial::LiveRetainedBasis
        | BankApplicationQueryDenial::LiveControls(_) => malformed(),
        BankApplicationQueryDenial::Installation(_)
        | BankApplicationQueryDenial::CapabilityInstallation(_)
        | BankApplicationQueryDenial::LiveForeignRuntime
        | BankApplicationQueryDenial::PreviewSession(_)
        => unavailable(),
        BankApplicationQueryDenial::ContinuationExecution(cause) => retained_execution::continuation(cause.kind()),
        BankApplicationQueryDenial::LiveOpen(cause) => retained_execution::live(cause.kind()),
        BankApplicationQueryDenial::PrincipalResolution(
            worth_query_host::facade::primary_graph::WorthQueryPrincipalResolutionDenialKind::Stopped(stop),
        ) => super::mutation_application::pending_execution_stop(stop),
        BankApplicationQueryDenial::PrincipalResolution(_) => stale(),
        BankApplicationQueryDenial::Limit(_) => exhausted(),
        BankApplicationQueryDenial::ProductSelection(kind) => product_selection(kind),
        BankApplicationQueryDenial::HistoricalCommitUnavailable => stale(),
        BankApplicationQueryDenial::OriginalPublicationAncestry(cause) => {
            super::operator_denial::denial(cause.as_ref())
        }
        BankApplicationQueryDenial::CapabilityAdmission(denial) => {
            authorization_denial(denial.kind())
        }
        BankApplicationQueryDenial::ScopeResolution(denial) => entity(&denial),
        BankApplicationQueryDenial::Admission(denial) => admission(denial.kind()),
        BankApplicationQueryDenial::Execution(denial) => execution(denial.kind()),
        BankApplicationQueryDenial::OutputSettlement(kind) => output_settlement::output_settlement(kind),
        BankApplicationQueryDenial::ManagedIndex(cause) => managed_index(&cause),
    }
}

pub(super) mod managed_index;
mod observation_read;
mod publication_read;
mod source_observation;
use managed_index::managed_index;

fn product_selection(
    cause: worth_query_host::facade::primary_graph::WorthQueryProductBranchAdmissionDenial,
) -> BankHttpDenial {
    use worth_query_host::facade::primary_graph::WorthQueryProductBranchAdmissionDenial as Selection;
    use worth_query_host::facade::product::WorthQueryProductBranchAdmissionRefusalKind as Refusal;
    match cause {
        Selection::Stopped(stop) => super::mutation_application::pending_execution_stop(stop),
        Selection::Refused(Refusal::ExpectedDescriptionVersionUnsupported { .. }) => {
            BankHttpDenial::new(Kind::UnsupportedProtocol, Next::CorrectRequest)
        }
        Selection::Refused(Refusal::ExpectedDescriptionNameInvalid) => malformed(),
        Selection::Refused(Refusal::ForeignOwner | Refusal::ObservationRejected) => stale(),
        Selection::Activation(_) if cause.is_transient() => unavailable(),
        Selection::Refused(
            Refusal::ForeignPhase
            | Refusal::ObservationStatePoisoned
            | Refusal::ProductActivationRefused(_),
        )
        | Selection::Activation(_) => internal_denied(),
        Selection::BridgeBasis(_) => unavailable(),
        _ => super::operator_denial::denial(&cause),
    }
}

fn admission(kind: WorthQueryApplicationQueryAdmissionDenialKind) -> BankHttpDenial {
    use WorthQueryApplicationQueryAdmissionDenialKind as Admission;
    match kind {
        Admission::ExecutionRequest(kind) => {
            super::mutation_application::pending_execution_denial(kind)
        }
        Admission::Authorization(kind) => authorization_denial(kind),
        Admission::InstalledQuery(_) | Admission::GraphReadPlan(_) => unavailable(),
        Admission::DisclosureGovernanceRequired
        | Admission::DisclosureContractInvalid
        | Admission::InternalComputationDenied => internal_denied(),
        Admission::Parameter(
            WorthQueryApplicationQueryParameterDenialKind::UnsupportedSortImplementation(_),
        ) => internal_denied(),
        _ => super::operator_denial::denial(&kind),
    }
}

fn execution(kind: WorthQueryApplicationOneShotDenialKind) -> BankHttpDenial {
    use WorthQueryApplicationOneShotDenialKind as Execution;
    match kind {
        Execution::ExecutionRequest(kind) => {
            super::mutation_application::pending_execution_denial(kind)
        }
        Execution::Content(cause) => super::relational_execution_denial::content(cause),
        Execution::Authorization(kind) => authorization_denial(kind),
        Execution::Projection(kind) => projection(kind),
        Execution::SourceObservationAllocation { kind, .. } => {
            super::advancement_denial::physical_allocation(kind)
        }
        Execution::CardinalityMismatch => internal_denied(),
        _ => super::operator_denial::denial(&kind),
    }
}

fn projection(kind: WorthQueryApplicationProjectionDenialKind) -> BankHttpDenial {
    use WorthQueryApplicationProjectionDenialKind as Projection;
    match kind {
        Projection::ValueDecode(cause) => value_decode(cause),
        Projection::DomainProjectionRejected => super::operator_denial::denial(&kind),
        _ => internal_denied(),
    }
}

pub(in crate::http::server) fn value_decode(
    cause: worth_query_host::facade::primary_graph::WorthQueryValueDecodeDenial,
) -> BankHttpDenial {
    use worth_query_host::facade::{
        primary_graph::WorthQueryValueDecodeDenial as Decode,
        runtime::{LeaseDenial, WorkCeilingDenial as Request},
    };
    match cause {
        Decode::Content(cause) => super::relational_execution_denial::content(cause),
        Decode::ContentProjectionWorkExceeded => exhausted(),
        Decode::RequiredContentFieldAbsent
        | Decode::ContentBasisUnavailable
        | Decode::ContentProjectionWorkOverflow => internal_denied(),
        Decode::Checkpoint(stop) => super::advancement_denial::request(Request::Stopped(stop)),
        Decode::Memory(limit) => super::advancement_denial::request(Request::Admission(
            LeaseDenial::MemoryExhausted(limit),
        )),
        Decode::Scope(request) => super::advancement_denial::request(request),
        Decode::Reservation(denial) => {
            super::advancement_denial::request(Request::Admission(denial))
        }
        Decode::AccountingOverflow | Decode::BindingContractMismatch | Decode::CodecRejected => {
            internal_denied()
        }
    }
}

fn entity(cause: &Entity) -> BankHttpDenial {
    use worth_query_host::facade::primary_graph::{
        relational_execution_kind, RelationalExecutionDenialCause as Native,
    };
    match cause.kind() {
        Resolve::Stopped(Native::WorkExhausted) => exhausted(),
        Resolve::Stopped(stop) => super::mutation_application::pending_execution_stop(
            relational_execution_kind(stop, None),
        ),
        Resolve::Refused(Refused::ForeignResolutionTruth) => stale(),
        Resolve::Refused(
            Refused::PrimaryGraphNotInstalled
            | Refused::FieldNotInstalled
            | Refused::EqualityIndexUnavailable,
        ) => unavailable(),
        // Candidate selection policy is owned by this server.
        Resolve::Refused(
            Refused::ForeignPhase
            | Refused::AmbiguousEntity
            | Refused::CorruptIdentityIndex
            | Refused::InvalidCandidateLimit
            | Refused::CandidateLimitExceeded { .. },
        ) => internal_denied(),
        _ => super::operator_denial::denial(cause),
    }
}

mod output_settlement;
pub(super) use output_settlement::original_receipt;
use output_settlement::output_settlement;
mod retained_execution;

const fn malformed() -> BankHttpDenial {
    BankHttpDenial::new(Kind::MalformedRequest, Next::CorrectRequest)
}

const fn cancelled() -> BankHttpDenial {
    BankHttpDenial::new(Kind::Cancelled, Next::Retry)
}

const fn deadline() -> BankHttpDenial {
    BankHttpDenial::new(Kind::DeadlineExceeded, Next::Retry)
}

const fn stale() -> BankHttpDenial {
    BankHttpDenial::new(Kind::Stale, Next::Refresh)
}

const fn unavailable() -> BankHttpDenial {
    BankHttpDenial::new(Kind::Unavailable, Next::Retry)
}

const fn exhausted() -> BankHttpDenial {
    BankHttpDenial::new(Kind::ResourceExhausted, Next::NarrowRequest)
}

const fn internal_denied() -> BankHttpDenial {
    BankHttpDenial::new(Kind::InternalDenied, Next::None)
}

#[cfg(test)]
mod entity_stop_tests;
#[cfg(test)]
#[path = "query_denial/execution_tests.rs"]
mod execution_tests;
#[cfg(test)]
#[path = "query_denial/producer_quote_tests.rs"]
mod producer_quote_tests;
#[cfg(test)]
#[path = "query_denial/request_stop_tests.rs"]
mod request_stop_tests;

#[cfg(test)]
mod content_stop_tests;
