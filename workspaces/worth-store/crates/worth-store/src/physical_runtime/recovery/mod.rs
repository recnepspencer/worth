//! Synchronous open under the media lock carried by the Store runtime.

mod blob_catalog;
mod blob_retirement;
mod checkpoint_obligation;
mod cleanup_orphans;
mod discover;
mod materialize;
pub(super) mod obligation_discharge;
mod reasons;
pub(super) mod refusal;
pub(super) mod release_checkpoint;
pub(super) mod replay_wal;
mod report;
pub(super) mod select_base;
#[cfg(test)]
mod tests;

use worth_proof::TransitionOutcome;

use crate::physical_runtime::{
    record_serving, AdmittedRecordPlacementPolicy, MediaOwnedPhysicalRuntime,
    PhysicalRecordInitialization, PhysicalStore, RecordServingState, ServingPhysicalRuntime,
};
#[cfg(feature = "certification-test-authority")]
use crate::physical_runtime::{PhysicalRecoveryProcessYieldpoint, PhysicalRecoveryYieldpointStage};

pub use reasons::*;
pub use report::{
    PhysicalOpenMode, PhysicalOpenOutcome, RecoveryFailureKind, RecoveryFailureReport,
    RecoveryOutcomeKind, RecoveryReportEnvelope,
};

pub(super) struct RecoveryOpen {
    report: RecoveryReportEnvelope,
    pub(super) wal: replay_wal::WalReplay,
    placement: AdmittedRecordPlacementPolicy,
    published_generation: u64,
    pub(super) obligations: obligation_discharge::RecoveryObligationPlan,
    pub(super) release_checkpoint: Option<Box<release_checkpoint::ReleaseCheckpoint>>,
    published_release_roots: Vec<worth_store_physical_format::DurablePhysicalRootManifest>,
    #[cfg(feature = "certification-test-authority")]
    yieldpoint: Option<PhysicalRecoveryProcessYieldpoint>,
}

impl PhysicalStore {
    /// Opens a record Store using the existing exclusive media lease and the
    /// storage budget validated at runtime admission.
    #[allow(
        clippy::result_large_err,
        reason = "the public W2 refusal includes its versioned partial report"
    )]
    pub fn open_or_recover(
        media: MediaOwnedPhysicalRuntime,
        request: PhysicalRecordInitialization,
        mode: PhysicalOpenMode,
    ) -> Result<PhysicalOpenOutcome, RecoveryFailureReport> {
        media.open_or_recover(request, mode)
    }
}

impl MediaOwnedPhysicalRuntime {
    /// Consumes the media owner and transfers its lease into the serving
    /// runtime on success.
    #[allow(
        clippy::result_large_err,
        reason = "the public W2 refusal includes its versioned partial report"
    )]
    pub fn open_or_recover(
        self,
        request: PhysicalRecordInitialization,
        mode: PhysicalOpenMode,
    ) -> Result<PhysicalOpenOutcome, RecoveryFailureReport> {
        let clock = self.monotonic_clock().clone();
        let started = clock.now();
        let media = self;
        #[cfg(feature = "certification-test-authority")]
        let (media, yieldpoint) = {
            let mut media = media;
            let yieldpoint = media.recovery_yieldpoint.take();
            (media, yieldpoint)
        };
        let mut recovery = RecoveryOpen {
            report: RecoveryReportEnvelope::new(media.store_identity()),
            wal: replay_wal::WalReplay::default(),
            placement: request.placement(),
            published_generation: 0,
            obligations: Default::default(),
            release_checkpoint: None,
            published_release_roots: Vec::new(),
            #[cfg(feature = "certification-test-authority")]
            yieldpoint,
        };
        let opened = recovery.open(media, request, mode);
        recovery
            .report
            .finish(clock.now().saturating_duration_since(started));
        match opened {
            Ok(runtime) => Ok(PhysicalOpenOutcome {
                runtime,
                report: recovery.report,
            }),
            Err(kind) => Err(RecoveryFailureReport {
                disposition: kind.disposition(),
                kind,
                partial_report: recovery.report,
            }),
        }
    }
}

impl RecoveryOpen {
    pub(super) fn carry_release_roots(&mut self, state: &RecordServingState) {
        for member in &self.wal.published_releases {
            let Some(generation) = member.payload.source_root_generation().checked_add(1) else {
                continue;
            };
            if let Some(root) = std::iter::once(&state.current_root)
                .chain(&state.prior_roots)
                .find(|root| root.generation() == generation)
            {
                self.published_release_roots.push(root.clone());
            }
        }
    }

    fn open(
        &mut self,
        media: MediaOwnedPhysicalRuntime,
        request: PhysicalRecordInitialization,
        mode: PhysicalOpenMode,
    ) -> Result<ServingPhysicalRuntime, RecoveryFailureKind> {
        let should_create = match discover::should_create(media.record_serving_media(), mode) {
            Ok(should_create) => should_create,
            Err(kind) => {
                media.close();
                return Err(kind);
            }
        };
        if should_create {
            let serving = self
                .finish_admission(media.initialize_record_store(request), |denial| {
                    denial.reason()
                })?;
            self.report.outcome = RecoveryOutcomeKind::CreatedFresh;
            self.report.recovered_generation = 1;
            self.report.blob_catalog_verified = true;
            return Ok(serving);
        }
        let outcome = record_serving::open(media, request.into_open(), Some(self));
        let runtime = self.finish_admission(outcome, |denial| denial.reason())?;
        if let Err(failure) = self.materialize(&runtime) {
            runtime.abort();
            return Err(failure);
        }
        Ok(runtime)
    }

    fn finish_admission<Denial>(
        &self,
        outcome: record_serving::RecordServingAdmissionOutcome<Denial>,
        reason: impl FnOnce(Denial) -> crate::physical_runtime::RecordBootstrapDenial,
    ) -> Result<ServingPhysicalRuntime, RecoveryFailureKind> {
        match outcome.into_raw() {
            TransitionOutcome::Success(runtime) => Ok(runtime),
            TransitionOutcome::Denied(denial) => Err(refusal::bootstrap(
                reason(denial),
                self.report.base_generation,
            )),
            TransitionOutcome::Failed(failure) => Err(refusal::construction(
                failure.cause(),
                self.report.base_generation,
                &self.wal,
            )),
            TransitionOutcome::RebindRequired(failure) => Err(refusal::rebind(failure.reason())),
            TransitionOutcome::Stale(stale) => {
                Err(RecoveryFailureKind::CorruptCheckpointOrManifest {
                    generation: self.report.base_generation,
                    reason: RecoveryCheckpointReason::Stale(stale.reason()),
                })
            }
            TransitionOutcome::Deferred(deferred) => match deferred {},
        }
    }

    pub(super) fn select(&mut self, state: &RecordServingState) {
        let generation = state.current_root.generation();
        self.report.base_generation = generation;
        self.report.recovered_generation = generation;
        self.wal.base_generation = generation;
    }

    pub(super) fn expect_publication(&mut self, generation: u64) {
        self.published_generation = generation;
    }

    pub(super) fn materialize(
        &mut self,
        runtime: &ServingPhysicalRuntime,
    ) -> Result<(), RecoveryFailureKind> {
        materialize::publish(runtime, self)
    }
}

#[cfg(feature = "certification-test-authority")]
fn pause(
    yieldpoint: Option<&PhysicalRecoveryProcessYieldpoint>,
    stage: PhysicalRecoveryYieldpointStage,
) -> Result<(), RecoveryFailureKind> {
    if let Some(yieldpoint) = yieldpoint {
        let wait = yieldpoint.pause_after(stage);
        if wait.is_interrupted() {
            return Err(RecoveryFailureKind::Interrupted { stage, wait });
        }
    }
    Ok(())
}
