//! Pin real Live history before the read; join and register only its actual image.
use super::*;

use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_contracts::facade::WorthQueryLiveAdmissionDenial;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

pub fn work_denial(
    cause: super::super::super::super::WorthQueryManagedIndexWorkDenial,
) -> ReceiverCause {
    ReceiverCause::Provider(ProviderExecutionDenial::Work(cause))
}
pub fn live_denial(cause: WorthQueryLiveAdmissionDenial) -> ReceiverCause {
    match cause {
        WorthQueryLiveAdmissionDenial::Execution(cause) => ReceiverCause::Execution(cause),
        WorthQueryLiveAdmissionDenial::Unavailable(_) => {
            ReceiverCause::Refused(Refusal::StaleImage)
        }
    }
}

mod coordination;
