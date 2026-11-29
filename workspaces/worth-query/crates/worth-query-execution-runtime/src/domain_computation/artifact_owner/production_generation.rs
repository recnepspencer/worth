use std::sync::Arc;

use super::{WorthQueryArtifactDenial, WorthQueryWorkflowArtifactRegistry};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryArtifactProductionGeneration(u64);

impl WorthQueryArtifactProductionGeneration {
    pub(super) const fn initial() -> Self {
        Self(1)
    }

    pub(super) fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }

    pub const fn ordinal(self) -> u64 {
        self.0
    }
}

pub struct WorthQueryArtifactProductionGenerationPending {
    pub(super) registry: Arc<WorthQueryWorkflowArtifactRegistry>,
    pub(super) prior: WorthQueryArtifactProductionGeneration,
    pub(super) next: WorthQueryArtifactProductionGeneration,
    active: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryArtifactProductionGenerationAbortFailure {
    prior: WorthQueryArtifactProductionGeneration,
    pending: WorthQueryArtifactProductionGeneration,
    denial: WorthQueryArtifactDenial,
}

impl WorthQueryArtifactProductionGenerationPending {
    pub(super) fn new(
        registry: Arc<WorthQueryWorkflowArtifactRegistry>,
        prior: WorthQueryArtifactProductionGeneration,
        next: WorthQueryArtifactProductionGeneration,
    ) -> Self {
        Self {
            registry,
            prior,
            next,
            active: true,
        }
    }

    pub const fn generation(&self) -> WorthQueryArtifactProductionGeneration {
        self.next
    }

    pub fn belongs_to(&self, registry: &Arc<WorthQueryWorkflowArtifactRegistry>) -> bool {
        Arc::ptr_eq(&self.registry, registry)
    }

    pub fn abort(mut self) -> Result<(), WorthQueryArtifactProductionGenerationAbortFailure> {
        let outcome = self
            .registry
            .abort_generation(self.prior, self.next)
            .map_err(
                |denial| WorthQueryArtifactProductionGenerationAbortFailure {
                    prior: self.prior,
                    pending: self.next,
                    denial,
                },
            );
        self.active = false;
        outcome
    }

    pub fn commit(mut self) -> WorthQueryArtifactProductionGenerationCommitted {
        self.registry.commit_generation(self.prior, self.next);
        self.active = false;
        WorthQueryArtifactProductionGenerationCommitted {
            registry: Arc::clone(&self.registry),
            prior: self.prior,
        }
    }
}

impl WorthQueryArtifactProductionGenerationAbortFailure {
    pub const fn prior_generation(&self) -> WorthQueryArtifactProductionGeneration {
        self.prior
    }

    pub const fn pending_generation(&self) -> WorthQueryArtifactProductionGeneration {
        self.pending
    }

    pub const fn denial(&self) -> &WorthQueryArtifactDenial {
        &self.denial
    }

    pub const fn detail(&self) -> &'static str {
        self.denial.detail()
    }
}

impl Drop for WorthQueryArtifactProductionGenerationPending {
    fn drop(&mut self) {
        if self.active {
            let _ = self.registry.abort_generation(self.prior, self.next);
        }
    }
}

pub struct WorthQueryArtifactProductionGenerationCommitted {
    registry: Arc<WorthQueryWorkflowArtifactRegistry>,
    prior: WorthQueryArtifactProductionGeneration,
}

impl WorthQueryArtifactProductionGenerationCommitted {
    pub fn belongs_to(&self, registry: &Arc<WorthQueryWorkflowArtifactRegistry>) -> bool {
        Arc::ptr_eq(&self.registry, registry)
    }

    pub const fn prior(&self) -> WorthQueryArtifactProductionGeneration {
        self.prior
    }
}

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQueryArtifactProductionGenerationAbortFailure, denial => worth_query_admission::query_denial_description!("query.runtime.artifact_production_generation_abort", from &denial.denial, "Artifact production generation abort failed."));

impl std::error::Error for WorthQueryArtifactProductionGenerationAbortFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.denial)
    }
}
