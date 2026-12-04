use std::{error::Error, fmt};
use worth_store::physical_runtime::{
    OwnershipReleaseOutcome, RecordBootstrapDenial, RecordBootstrapFailure,
    RecordServingRebindReason, RecordServingStaleReason,
};

/// The Store's exact reason for refusing to open a serving record store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplicationHomeServingOpenCause {
    Denied(RecordBootstrapDenial),
    Stale(RecordServingStaleReason),
    RebindRequired(RecordServingRebindReason),
    Failed(RecordBootstrapFailure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplicationHomeServingOpenRefusal {
    cause: ApplicationHomeServingOpenCause,
    release: OwnershipReleaseOutcome,
}

impl ApplicationHomeServingOpenRefusal {
    pub(super) fn new(
        cause: ApplicationHomeServingOpenCause,
        release: OwnershipReleaseOutcome,
    ) -> Self {
        Self { cause, release }
    }

    pub fn cause(&self) -> &ApplicationHomeServingOpenCause {
        &self.cause
    }

    pub fn release(&self) -> OwnershipReleaseOutcome {
        self.release
    }
}

impl fmt::Display for ApplicationHomeServingOpenRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.cause {
            ApplicationHomeServingOpenCause::Denied(_) => "Store serving admission was denied.",
            ApplicationHomeServingOpenCause::Stale(_) => "Store serving admission was stale.",
            ApplicationHomeServingOpenCause::RebindRequired(_) => {
                "Store serving admission requires rebinding."
            }
            ApplicationHomeServingOpenCause::Failed(_) => "Store serving admission failed.",
        })
    }
}

impl Error for ApplicationHomeServingOpenRefusal {}
