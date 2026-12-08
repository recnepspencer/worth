//! Admission of the actual Store task, with an observer only on the cert door.
use std::sync::Arc;
use worth_store::physical_runtime::{PhysicalStoreCloseTask, ServingPhysicalRuntime};

pub(super) enum PhysicalCloseStart {
    Ordinary,
    #[cfg(feature = "certification-test-authority")]
    Observed(Box<dyn FnOnce(&worth_store::physical_runtime::PhysicalStoreClosePlan) + Send>),
}

impl PhysicalCloseStart {
    pub(super) fn start(
        self,
        serving: &Arc<ServingPhysicalRuntime>,
    ) -> std::io::Result<PhysicalStoreCloseTask> {
        match self {
            Self::Ordinary => PhysicalStoreCloseTask::start_shared(serving),
            #[cfg(feature = "certification-test-authority")]
            Self::Observed(observe) => {
                PhysicalStoreCloseTask::start_shared_observing(serving, observe)
            }
        }
    }
}
