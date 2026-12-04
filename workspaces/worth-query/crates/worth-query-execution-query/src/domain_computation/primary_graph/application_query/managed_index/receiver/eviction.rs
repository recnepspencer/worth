//! Admitted cleanup uses the real selected Native image, never an old handle root.
use super::super::retention::WorthQueryManagedIndexLifecycleDenial;
use super::*;

fn lifecycle(cause: WorthQueryManagedIndexLifecycleDenial) -> ReceiverCause {
    ReceiverCause::Provider(ProviderExecutionDenial::Lifecycle(cause))
}

mod coordination;
