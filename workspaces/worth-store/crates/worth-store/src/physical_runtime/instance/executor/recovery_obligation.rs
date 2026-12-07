use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;
use worth_store_physical_format::RecordFrameCoordinate;

use super::PhysicalWorkExecutor;
use crate::physical_runtime::{
    work::PhysicalEffectExposure, DispatchedPhysicalWork, PhysicalEffectRecoveryObligation,
    PhysicalWorkDurabilityRequirement, PhysicalWorkPreEffectDenial, PhysicalWorkRecoveryTarget,
};

pub(super) fn completion_recovery(
    completion: &crate::physical_runtime::PhysicalDispatchCompletion,
) -> PhysicalEffectRecoveryObligation {
    if matches!(
        completion,
        crate::physical_runtime::PhysicalDispatchCompletion::Bound
    ) {
        PhysicalEffectRecoveryObligation::Cleared
    } else {
        PhysicalEffectRecoveryObligation::Retained
    }
}

impl PhysicalWorkExecutor {
    pub(super) fn prepare_effect_recovery(
        &self,
        dispatched: &DispatchedPhysicalWork,
        target: PhysicalWorkRecoveryTarget,
        payload_digest: Option<[u8; 32]>,
    ) -> Result<
        crate::physical_runtime::work::PreparedPhysicalEffect<'_>,
        PhysicalWorkPreEffectDenial,
    > {
        self.prepare_exposed_recovery(
            dispatched,
            target,
            payload_digest,
            PhysicalEffectExposure::Target,
        )
    }

    /// Prepares the obligation of a range write to bytes no durable root
    /// reads: a new artifact, a freshly allocated arena extent or a root
    /// candidate's frame. Buffered, it journals only if retained; a
    /// synchronized write keeps its record until its bytes are durable.
    pub(super) fn prepare_unreached_range_recovery(
        &self,
        dispatched: &DispatchedPhysicalWork,
        coordinate: RecordFrameCoordinate,
        payload_digest: [u8; 32],
    ) -> Result<
        crate::physical_runtime::work::PreparedPhysicalEffect<'_>,
        PhysicalWorkPreEffectDenial,
    > {
        let exposure = match dispatched.intent().durability() {
            PhysicalWorkDurabilityRequirement::ArtifactRangeWrite(
                ArtifactRangeWriteDurabilityRequirement::BufferedWrite,
            ) => PhysicalEffectExposure::UnreachedBufferedWrite,
            _ => PhysicalEffectExposure::Target,
        };
        self.prepare_exposed_recovery(
            dispatched,
            PhysicalWorkRecoveryTarget::Range(coordinate),
            Some(payload_digest),
            exposure,
        )
    }

    fn prepare_exposed_recovery(
        &self,
        dispatched: &DispatchedPhysicalWork,
        target: PhysicalWorkRecoveryTarget,
        payload_digest: Option<[u8; 32]>,
        exposure: PhysicalEffectExposure,
    ) -> Result<
        crate::physical_runtime::work::PreparedPhysicalEffect<'_>,
        PhysicalWorkPreEffectDenial,
    > {
        self.recovery
            .prepare(
                &self.media,
                dispatched.intent().identity(),
                dispatched.intent().operation(),
                target,
                payload_digest,
                exposure,
            )
            .map_err(|_| PhysicalWorkPreEffectDenial::RecoveryJournalUnavailable)
    }

    /// Settles the obligation of an effect refused before it started.
    pub(super) fn abandon_effect_recovery(
        &self,
        prepared: crate::physical_runtime::work::PreparedPhysicalEffect<'_>,
    ) -> PhysicalEffectRecoveryObligation {
        if self.recovery.abandon(&self.media, prepared).is_ok() {
            PhysicalEffectRecoveryObligation::Cleared
        } else {
            PhysicalEffectRecoveryObligation::Retained
        }
    }

    pub(super) fn finish_effect_recovery(
        &self,
        prepared: crate::physical_runtime::work::PreparedPhysicalEffect<'_>,
        physical: PhysicalEffectRecoveryObligation,
    ) -> PhysicalEffectRecoveryObligation {
        match physical {
            PhysicalEffectRecoveryObligation::Retained
            | PhysicalEffectRecoveryObligation::RetainedWithoutRecord => {
                match self.recovery.retain(&self.media, prepared) {
                    Ok(()) => PhysicalEffectRecoveryObligation::Retained,
                    Err(()) => PhysicalEffectRecoveryObligation::RetainedWithoutRecord,
                }
            }
            PhysicalEffectRecoveryObligation::Cleared => {
                if self.recovery.finish(&self.media, prepared).is_ok() {
                    PhysicalEffectRecoveryObligation::Cleared
                } else {
                    PhysicalEffectRecoveryObligation::Retained
                }
            }
        }
    }
}
