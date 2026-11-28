use worth_store_physical_format::RecordArtifactFile;

#[cfg(feature = "certification-test-authority")]
pub(super) struct RetirementIntentGate {
    armed: std::sync::atomic::AtomicBool,
    arrived: std::sync::atomic::AtomicBool,
    release: std::sync::atomic::AtomicBool,
}

#[cfg(feature = "certification-test-authority")]
impl RetirementIntentGate {
    pub(super) const fn new() -> Self {
        Self {
            armed: std::sync::atomic::AtomicBool::new(false),
            arrived: std::sync::atomic::AtomicBool::new(false),
            release: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

use super::RecordPublicationDirector;
use crate::physical_runtime::durability::{
    encode_retirement, DisplacedArtifact, PhysicalRootPublicationWorkFailure, RetiredArtifact,
    ScheduledMaintenanceDenial,
};
use crate::physical_runtime::{
    PhysicalPublicationEffect, PhysicalRetirementDenial, PhysicalSchedulerDenial,
    PhysicalWalAppendFailureCause, PhysicalWorkEffectFate, PhysicalWorkSettlementEvidence,
};

impl RecordPublicationDirector {
    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn certification_try_hold_retirement_owner(
        &self,
    ) -> Option<std::sync::MutexGuard<'_, ()>> {
        self.try_begin_retirement()
    }

    pub(in crate::physical_runtime) fn completed_displaced_exact(
        &self,
        expected: DisplacedArtifact,
    ) -> Option<DisplacedArtifact> {
        self.root_owner.completed_displaced_exact(expected)
    }

    /// One in-flight retirement owns the claim. A concurrent caller must not
    /// append its own intent after this attempt has completed.
    pub(super) fn try_begin_retirement(&self) -> Option<std::sync::MutexGuard<'_, ()>> {
        match self.retirement_owner.try_lock() {
            Ok(guard) => Some(guard),
            Err(std::sync::TryLockError::WouldBlock) => None,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        }
    }

    /// Commits a durable retirement intent for a freshly claimed, already
    /// checkpoint-covered displaced artifact.
    pub(super) fn commit_fresh_retirement_intent(
        &self,
        displaced: DisplacedArtifact,
    ) -> Result<(), PhysicalRetirementDenial> {
        if matches!(
            displaced.artifact,
            RetiredArtifact::Extent { .. } | RetiredArtifact::Arena { .. }
        ) {
            if let Err(denial) = self.prepare_extent_release(displaced) {
                self.root_owner.revert_displaced_claim(displaced.artifact);
                return Err(denial);
            }
            // `prepare_extent_release` installed `PendingRetirementRelease`;
            // never revert `garbage.claimed` once it is active.
            self.commit_extent_release_intent().map(|_| ())
        } else {
            if let Some(denial) = self.root_owner.blocked_retirement(&displaced) {
                self.root_owner.revert_displaced_claim(displaced.artifact);
                return Err(denial);
            }
            #[cfg(feature = "certification-test-authority")]
            self.wait_retirement_intent_gate();
            let intent = encode_retirement(
                displaced.artifact,
                false,
                displaced.source_root,
                displaced.bytes,
                None,
            );
            if let Err(denial) = self.append_retirement(&intent) {
                if denial != PhysicalRetirementDenial::Waiting {
                    self.root_owner.revert_displaced_claim(displaced.artifact);
                }
                return Err(denial);
            }
            Ok(())
        }
    }

    pub(super) fn revert_retirement_claim(&self, artifact: RetiredArtifact) {
        self.root_owner.revert_displaced_claim(artifact);
    }

    pub(super) fn finish_retirement(
        &self,
        displaced: DisplacedArtifact,
        checkpoint: Option<&crate::physical_runtime::CompletedPhysicalCheckpoint>,
    ) -> Result<(), PhysicalRetirementDenial> {
        #[cfg(any(test, feature = "certification-test-authority"))]
        let skip_coverage = crate::physical_runtime::barrier_trace::m8_skip_checkpoint_coverage();
        #[cfg(not(any(test, feature = "certification-test-authority")))]
        let skip_coverage = false;
        if let Some(checkpoint) = checkpoint {
            let captured = checkpoint.basis().source().root().generation();
            // Canonical coverage before prune, decided by the verified planner.
            if !skip_coverage
                && !crate::physical_runtime::durability::checkpoint_covers(&displaced, captured)
            {
                return Err(PhysicalRetirementDenial::Checkpoint);
            }
        } else if !skip_coverage {
            return Err(PhysicalRetirementDenial::Checkpoint);
        }
        if matches!(
            displaced.artifact,
            RetiredArtifact::Extent { .. } | RetiredArtifact::Arena { .. }
        ) {
            return self.finish_extent_release(displaced);
        }
        if let Some(denial) = self.root_owner.blocked_retirement(&displaced) {
            self.root_owner.revert_displaced_claim(displaced.artifact);
            return Err(denial);
        }
        #[cfg(feature = "certification-test-authority")]
        if self
            .stop_before_retirement_delete
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            return Err(PhysicalRetirementDenial::Delete);
        }
        self.delete_displaced(displaced.artifact)?;
        #[cfg(feature = "certification-test-authority")]
        if self
            .stop_after_retirement_delete
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            return Err(PhysicalRetirementDenial::Delete);
        }
        let completion = encode_retirement(
            displaced.artifact,
            true,
            displaced.source_root,
            displaced.bytes,
            None,
        );
        self.append_retirement(&completion)?;
        self.root_owner.complete_displaced(displaced.artifact);
        Ok(())
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn arm_retirement_intent_gate(&self) {
        self.retirement_intent_gate
            .release
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.retirement_intent_gate
            .arrived
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.retirement_intent_gate
            .armed
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn retirement_intent_arrived(&self) -> bool {
        self.retirement_intent_gate
            .arrived
            .load(std::sync::atomic::Ordering::Acquire)
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn release_retirement_intent_gate(&self) {
        self.retirement_intent_gate
            .release
            .store(true, std::sync::atomic::Ordering::Release);
    }

    #[cfg(feature = "certification-test-authority")]
    fn wait_retirement_intent_gate(&self) {
        if !self
            .retirement_intent_gate
            .armed
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        self.retirement_intent_gate
            .arrived
            .store(true, std::sync::atomic::Ordering::Release);
        while !self
            .retirement_intent_gate
            .release
            .load(std::sync::atomic::Ordering::Acquire)
        {
            std::thread::yield_now();
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn arm_retirement_kill(
        &self,
        seam: u8,
    ) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
        self.retirement_kill_arrived
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.retirement_kill_seam
            .store(seam, std::sync::atomic::Ordering::Release);
        std::sync::Arc::clone(&self.retirement_kill_arrived)
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn pause_retirement_kill(&self, seam: u8) {
        if self
            .retirement_kill_seam
            .load(std::sync::atomic::Ordering::Acquire)
            != seam
        {
            return;
        }
        self.retirement_kill_arrived
            .store(true, std::sync::atomic::Ordering::Release);
        loop {
            std::thread::park();
        }
    }

    fn append_retirement(&self, payload: &[u8]) -> Result<(), PhysicalRetirementDenial> {
        match self.wal.append_scheduled_maintenance(payload) {
            Ok(()) => Ok(()),
            Err(ScheduledMaintenanceDenial::NotStarted(cause)) if scheduler_waiting(&cause) => {
                Err(PhysicalRetirementDenial::Waiting)
            }
            Err(ScheduledMaintenanceDenial::NotStarted(_)) => {
                Err(PhysicalRetirementDenial::WalPlan)
            }
            Err(ScheduledMaintenanceDenial::Write) => Err(PhysicalRetirementDenial::WalWrite),
            Err(ScheduledMaintenanceDenial::WrittenAwaitingBarrier { .. }) => {
                Err(PhysicalRetirementDenial::Waiting)
            }
            Err(ScheduledMaintenanceDenial::Sync) => Err(PhysicalRetirementDenial::WalSync),
            Err(ScheduledMaintenanceDenial::Finish) => Err(PhysicalRetirementDenial::WalFinish),
        }
    }

    /// Deletes every file of the claimed generation, then synchronizes the
    /// containing directory. A crash between files leaves the durable intent,
    /// and resumption treats an already-absent file as removed.
    pub(super) fn delete_displaced(
        &self,
        artifact: RetiredArtifact,
    ) -> Result<(), PhysicalRetirementDenial> {
        let permit = self
            .root_owner
            .removal_permit(artifact)
            .ok_or(PhysicalRetirementDenial::Delete)?;
        for file in artifact.files() {
            self.execute_record_effect(
                file,
                PhysicalPublicationEffect::RemoveArtifact,
                Some(permit),
            )?;
        }
        #[cfg(feature = "certification-test-authority")]
        self.pause_retirement_kill(2);
        // RemoveArtifact completes only after its backend has synchronized the
        // actual containing directory (including an already-absent retry).
        Ok(())
    }
}

impl RecordPublicationDirector {
    fn execute_record_effect(
        &self,
        artifact: RecordArtifactFile,
        effect: PhysicalPublicationEffect,
        permit: Option<crate::physical_runtime::durability::RetirementRemovalPermit>,
    ) -> Result<(), PhysicalRetirementDenial> {
        let settled = self
            .root_work
            .execute_record_effect(artifact, effect, 1, permit)
            .map_err(retirement_work_denial)?;
        match settled.evidence() {
            PhysicalWorkSettlementEvidence::PublicationEffect { .. }
                if settled.evidence().fate() == PhysicalWorkEffectFate::PublicationCompleted =>
            {
                Ok(())
            }
            _ => Err(PhysicalRetirementDenial::Delete),
        }
    }
}

fn retirement_work_denial(failure: PhysicalRootPublicationWorkFailure) -> PhysicalRetirementDenial {
    match failure {
        PhysicalRootPublicationWorkFailure::Scheduler(
            PhysicalSchedulerDenial::OwedBackgroundTurn
            | PhysicalSchedulerDenial::EffectConflict
            | PhysicalSchedulerDenial::EffectSlotsExhausted,
        )
        | PhysicalRootPublicationWorkFailure::SchedulerReservation(
            crate::physical_runtime::RecordSchedulerReservationDenial::OwedBackgroundTurn,
        ) => PhysicalRetirementDenial::Waiting,
        _ => PhysicalRetirementDenial::Delete,
    }
}

fn scheduler_waiting(cause: &PhysicalWalAppendFailureCause) -> bool {
    matches!(
        cause,
        PhysicalWalAppendFailureCause::Scheduler(
            PhysicalSchedulerDenial::OwedBackgroundTurn
                | PhysicalSchedulerDenial::EffectConflict
                | PhysicalSchedulerDenial::EffectSlotsExhausted
        )
    )
}
