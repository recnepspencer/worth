use crate::domain_computation::WorthQueryGraphProviderFailure;

pub use worth_query_execution_foundation::facade::domain_computation::managed_run_vocabulary::{
    WorthQueryProviderExecutionDestructorDisposition,
    WorthQueryProviderExecutionDisposalDisposition,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryProviderExecutionReleaseEvidence {
    disposal: ProviderExecutionDisposal,
    destructor: WorthQueryProviderExecutionDestructorDisposition,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum ProviderExecutionDisposal {
    Completed,
    Rejected(WorthQueryGraphProviderFailure),
    Panicked,
}

impl WorthQueryProviderExecutionReleaseEvidence {
    pub(super) fn new(
        disposal: ProviderExecutionDisposal,
        destructor: WorthQueryProviderExecutionDestructorDisposition,
    ) -> Self {
        Self {
            disposal,
            destructor,
        }
    }

    pub const fn disposal(&self) -> WorthQueryProviderExecutionDisposalDisposition {
        match self.disposal {
            ProviderExecutionDisposal::Completed => {
                WorthQueryProviderExecutionDisposalDisposition::Completed
            }
            ProviderExecutionDisposal::Rejected(_) => {
                WorthQueryProviderExecutionDisposalDisposition::Rejected
            }
            ProviderExecutionDisposal::Panicked => {
                WorthQueryProviderExecutionDisposalDisposition::Panicked
            }
        }
    }

    pub fn disposal_failure_detail(&self) -> Option<&str> {
        match &self.disposal {
            ProviderExecutionDisposal::Rejected(cause) => Some(cause.detail()),
            ProviderExecutionDisposal::Completed | ProviderExecutionDisposal::Panicked => None,
        }
    }

    pub const fn destructor(&self) -> WorthQueryProviderExecutionDestructorDisposition {
        self.destructor
    }

    pub const fn recovery_required(&self) -> bool {
        !matches!(self.disposal, ProviderExecutionDisposal::Completed)
            || matches!(
                self.destructor,
                WorthQueryProviderExecutionDestructorDisposition::Panicked
            )
    }
}
