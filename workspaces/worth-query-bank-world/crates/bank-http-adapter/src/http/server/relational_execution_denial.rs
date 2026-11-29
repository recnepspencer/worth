//! HTTP disposition shared by every retained Relational execution cause.
use super::super::protocol::{
    BankHttpDenial, BankHttpDenialKind as Kind, BankHttpNextAction as Next,
};
use super::operator_denial;
use worth_query_host::facade::primary_graph::RelationalExecutionDenialCause as Cause;

pub(super) fn denial(cause: Cause) -> BankHttpDenial {
    match cause {
        Cause::Content(cause) => content(cause.into()),
        Cause::WorkerLimitExceedsParent
        | Cause::MemoryLimitExceedsParent
        | Cause::WorkLimitExceedsParent => {
            BankHttpDenial::new(Kind::ResourceExhausted, Next::NarrowRequest)
        }
        Cause::NestedStopped | Cause::AllocationFailed => {
            BankHttpDenial::new(Kind::Unavailable, Next::Retry)
        }
        Cause::ProjectionContract(_)
        | Cause::HistoricalVisibility(_)
        | Cause::UnrelatedNestedLease
        | Cause::NoActiveExecutionScope
        | Cause::EquivalenceContractUnavailable
        | Cause::UncheckedCustomKernel
        | Cause::ExpectedIdentitiesNotCanonical => {
            BankHttpDenial::new(Kind::InternalDenied, Next::ContactOperator)
        }
        _ => operator_denial::denial(&cause),
    }
}

pub(super) fn content(
    cause: worth_query_host::facade::primary_graph::RelationalContentDenial,
) -> BankHttpDenial {
    use worth_query_host::facade::primary_graph::RelationalContentDenial as Content;
    match cause {
        Content::Execution(cause) => denial(cause),
        Content::BackingUnavailable { .. }
        | Content::HistoryNotResident
        | Content::SizeLimit { .. } => operator_denial::denial(&cause),
        _ => BankHttpDenial::new(Kind::InternalDenied, Next::ContactOperator),
    }
}

use worth_query_host::facade::primary_graph::CompanionPreflightStop;

pub(super) fn companion(cause: CompanionPreflightStop) -> BankHttpDenial {
    match cause {
        CompanionPreflightStop::Execution(cause) => denial(cause),
        _ => operator_denial::denial(&cause),
    }
}
