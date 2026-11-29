use crate::domain_computation::{
    WorthQueryProviderExecutionDestructorDisposition,
    WorthQueryProviderExecutionDisposalDisposition, WorthQueryProviderExecutionReleaseEvidence,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryReadmissionRestoredExecutionCleanupInspection {
    release: WorthQueryProviderExecutionReleaseEvidence,
}

impl WorthQueryReadmissionRestoredExecutionCleanupInspection {
    pub fn capture(release: &WorthQueryProviderExecutionReleaseEvidence) -> Self {
        Self {
            release: release.clone(),
        }
    }

    pub const fn disposal(&self) -> WorthQueryProviderExecutionDisposalDisposition {
        self.release.disposal()
    }

    pub fn disposal_failure_detail(&self) -> Option<&str> {
        self.release.disposal_failure_detail()
    }

    pub const fn destructor(&self) -> WorthQueryProviderExecutionDestructorDisposition {
        self.release.destructor()
    }

    pub const fn recovery_required(&self) -> bool {
        self.release.recovery_required()
    }
}
