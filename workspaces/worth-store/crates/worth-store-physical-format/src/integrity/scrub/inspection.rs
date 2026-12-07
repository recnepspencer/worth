use crate::integrity::observation::PhysicalIntegrityObservationOutcome;
use crate::integrity::validation::PhysicalArtifactScope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalIntegrityScrubInspection {
    outcome: PhysicalIntegrityObservationOutcome,
    selector_identity: Option<crate::RootSelectorIdentity>,
}

impl PhysicalIntegrityScrubInspection {
    pub const fn new(outcome: PhysicalIntegrityObservationOutcome) -> Self {
        Self {
            outcome,
            selector_identity: None,
        }
    }

    pub const fn scope(self) -> PhysicalArtifactScope {
        self.outcome.scope()
    }

    pub const fn outcome(self) -> PhysicalIntegrityObservationOutcome {
        self.outcome
    }

    pub(crate) const fn with_selector_identity(
        mut self,
        identity: crate::RootSelectorIdentity,
    ) -> Self {
        self.selector_identity = Some(identity);
        self
    }

    pub const fn selector_identity(self) -> Option<crate::RootSelectorIdentity> {
        self.selector_identity
    }
}
