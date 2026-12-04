//! Computation failures enter the handler topology without rendering their source.

use super::*;
use crate::domain_computation::primary_graph::application_entry::mutation::HandlerInterruption;
use crate::domain_computation::primary_graph::handler::outcome::{
    HandlerExecutionDenial, HandlerFailure,
};

impl<Domain> From<WorthQueryManagedComputationInterruption> for HandlerFailure<Domain> {
    fn from(cause: WorthQueryManagedComputationInterruption) -> Self {
        Self::Interrupted(match cause {
            WorthQueryManagedComputationInterruption::Cancelled => HandlerInterruption::Cancelled,
            WorthQueryManagedComputationInterruption::DeadlineExceeded => {
                HandlerInterruption::DeadlineExceeded
            }
        })
    }
}

impl<Domain, Stopped> From<WorthQueryManagedComputationDenial<Stopped>> for HandlerFailure<Domain>
where
    Stopped: Into<HandlerFailure<Domain>>,
{
    fn from(cause: WorthQueryManagedComputationDenial<Stopped>) -> Self {
        match into_owner_result(cause) {
            Ok(cause) => cause.into(),
            Err(native) => native.map_domain(|never| match never {}),
        }
    }
}

/// Separates a deliberate owner outcome from native request failure when
/// an adapter gives that owner outcome a domain-specific success meaning.
pub fn into_owner_result<Stopped>(
    cause: WorthQueryManagedComputationDenial<Stopped>,
) -> Result<Stopped, HandlerFailure<std::convert::Infallible>> {
    match cause {
        WorthQueryManagedComputationDenial::Owner(cause) => Ok(cause),
        WorthQueryManagedComputationDenial::Interrupted(cause) => Err(cause.into()),
        WorthQueryManagedComputationDenial::Panicked => {
            Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                WorthQueryManagedComputationDenial::<std::convert::Infallible>::Panicked,
            )))
        }
        WorthQueryManagedComputationDenial::Resource(cause) => {
            Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                WorthQueryManagedComputationDenial::<std::convert::Infallible>::Resource(cause),
            )))
        }
        WorthQueryManagedComputationDenial::NestedPatternStopped => {
            Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                WorthQueryManagedComputationDenial::<std::convert::Infallible>::NestedPatternStopped,
            )))
        }
    }
}

impl<Domain, Stopped> From<WorthQueryPartitionedComputationDenial<Stopped>>
    for HandlerFailure<Domain>
where
    Stopped: Into<HandlerFailure<Domain>> + std::fmt::Debug + Send + Sync + 'static,
{
    fn from(cause: WorthQueryPartitionedComputationDenial<Stopped>) -> Self {
        match cause {
            WorthQueryPartitionedComputationDenial::Owner(cause)
            | WorthQueryPartitionedComputationDenial::Partition {
                cause: WorthQueryComputationPartitionStop::Owner(cause),
                ..
            } => cause.into(),
            WorthQueryPartitionedComputationDenial::Interrupted(cause)
            | WorthQueryPartitionedComputationDenial::Partition {
                cause: WorthQueryComputationPartitionStop::Interrupted(cause),
                ..
            } => cause.into(),
            cause => Self::Execution(HandlerExecutionDenial::new(cause)),
        }
    }
}

pub fn managed_advancement_denial<Stopped>(
    cause: worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
) -> WorthQueryManagedComputationDenial<Stopped> {
    match cause {
        worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Resource(cause) => {
            WorthQueryManagedComputationDenial::Resource(cause)
        }
        worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Interrupted(
            cause,
        ) => WorthQueryManagedComputationDenial::Interrupted(cause),
        worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::NestedStopped => {
            WorthQueryManagedComputationDenial::NestedPatternStopped
        }
        worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::NestedOpening => {
            WorthQueryManagedComputationDenial::Resource(Resource::NestedAdvancementOpening)
        }
        worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Panicked => {
            WorthQueryManagedComputationDenial::Panicked
        }
    }
}
