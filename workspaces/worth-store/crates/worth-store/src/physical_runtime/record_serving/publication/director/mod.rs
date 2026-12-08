//! Coordinates root publication, compaction, displaced retirement and checkpoints.
//!
//! A retirement pass claims its lane before taking any other guard. Pending
//! release work may take the publication serial or the evacuation lock.
//! Checkpoint cutover and copy admission fence installs before the
//! publication serial. The unfenced checkpoint drain takes only the serial.
//! Publication can briefly enqueue a superseded inline generation under the
//! serial. Queue consumers pop a generation before using root or media ports.
//!
//! Copy admission takes the install fence before the copy session. The copy
//! session precedes the obligation slot, its obligation, and the destination
//! claim. Copy admission (with only session and slot held) and evacuation
//! may take the preparation guard. Preparation restoration takes the
//! destination claim before the arena allocator. No code enters preparation
//! holding a destination claim or arena allocator guard.
//!
//! Checkpoint roster and covering witness locks are independent. The callers
//! release them before checkpoint execution or media work.

#[cfg(feature = "certification-test-authority")]
use std::sync::atomic::{AtomicBool, AtomicU8};
use std::sync::Arc;
use worth_store_physical_format::{DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest};

use super::super::{
    residency::PhysicalResidencyWorkPort, AdmittedPhysicalRecordFormat, AdmittedRecordAccessPolicy,
    CanonicalRecordMutationPort, CanonicalRecordReadPort, RecordAllocationFrontier,
    RecordFramePorts, RecordPublicationResidueObservation,
};
use crate::physical_runtime::instance::PhysicalStoreWorkRuntime;
use arena_compaction::{
    arena_evacuation, arena_evacuation_producer, artifact_scope, extent_record_rewrite,
    rewrite_anchor, selected_segment_rewrite,
};
use checkpoint::{publication_retention, selected_manifest_pins};
use displaced_retirement::release_head_preparation;
use root_state::{committed_publication, committed_staging};

mod arena_compaction;
#[cfg(feature = "certification-test-authority")]
mod certification_hooks;
#[cfg(feature = "certification-test-authority")]
mod certification_submission;
mod checkpoint;
mod construction;
mod displaced_retirement;
mod durable_data;
mod durable_preparation;
mod lifecycle;
mod managed_mutation;
mod manifest_residue;
mod pre_seal_cancellation;
mod record_anchor_planning;
mod record_append_fingerprint;
mod recovery;
mod reuse_claim;
mod root_state;
mod submission;
#[cfg(feature = "certification-test-authority")]
mod tier_epoch;
mod wal_data_planning;

pub(in crate::physical_runtime) use arena_compaction::extent_copy;
pub(super) use arena_compaction::{sealed_page_scan, sealed_repack_source};
pub(in crate::physical_runtime::record_serving) use arena_evacuation::ArenaEvacuationSelection;
pub use arena_evacuation_producer::PhysicalArenaEvacuationPreparationOutcome;
#[cfg(feature = "certification-test-authority")]
pub(in crate::physical_runtime) use displaced_retirement::OwnedRetirementLaneClaim;
pub(in crate::physical_runtime) use publication_retention::AdmittedPublicationRetention;
pub(in crate::physical_runtime) use selected_manifest_pins::{
    checkpoint_pin_scan_bytes, SelectedBlobManifestPins,
};

use crate::physical_runtime::durability::{
    DisplacedArtifact, PhysicalBlobReclaimAdmissionDenial, PhysicalBlobSessionClaim,
    PhysicalBlobTerminalAdmissionDenial, PhysicalMutationCheckpoint,
    PhysicalMutationIdempotencyRuntimeAuthority, PhysicalMutationPauseGate, PhysicalReclaimAttempt,
    PhysicalRecoveredOriginalDropNoDurableEffect, PhysicalRootPublicationWorkPort,
    PhysicalWalAppendPort, PhysicalWalGroupBarrierPort, ReleaseCertificateCapacityDenial,
    ReleaseCertificateCapacityLease, ReleaseHeadCapacityCharge, RetirementRecord,
    ServingCheckpointCustody,
};
use crate::physical_runtime::lifecycle::LifecycleState;
use crate::physical_runtime::record_serving::lifecycle::record_lifecycle::RecordReaderLeaseFactory;
use crate::physical_runtime::stability::RootProtectionRegistry;
use crate::physical_runtime::{
    LifecycleGeneration, PhysicalDurabilityObservation, PhysicalMutationObservation,
    PhysicalProtectedRootObservation, PhysicalRecoveryAllocationAdmission,
    PhysicalSignalProfileIdentity, PhysicalWorkSemanticBasis,
};
pub use artifact_scope::{InlineArtifactRewritePlanDenial, PlannedInlineRewriteArtifact};
#[cfg(feature = "certification-test-authority")]
pub use certification_submission::CertificationPhysicalRecordSubmission;
pub use submission::PhysicalRecordSubmission;

pub(in crate::physical_runtime) struct RecordPublicationDirector {
    roots: root_state::RootStateOwner,
    compaction: arena_compaction::ArenaCompactionOwner,
    retirement: displaced_retirement::DisplacedRetirementQueue,
    checkpoints: checkpoint::CheckpointCoordinator,
}

// The replay implementation in recovery.rs accesses these fields directly.
// Only the director subtree can access the root state's ports and guards.
impl std::ops::Deref for RecordPublicationDirector {
    type Target = root_state::RootStateOwner;

    fn deref(&self) -> &Self::Target {
        &self.roots
    }
}

pub(in crate::physical_runtime) struct RecordPublicationFoundation {
    pub(in crate::physical_runtime) serving_custody: ServingCheckpointCustody,
    pub(in crate::physical_runtime) reader_factory: RecordReaderLeaseFactory,
    pub(in crate::physical_runtime) read_protection: Arc<RootProtectionRegistry>,
    pub(in crate::physical_runtime) idempotency: PhysicalMutationIdempotencyRuntimeAuthority,
    pub(in crate::physical_runtime) durability: PhysicalDurabilityObservation,
    pub(in crate::physical_runtime) signal_profile: PhysicalSignalProfileIdentity,
    pub(in crate::physical_runtime) security_basis: [u8; 32],
    pub(in crate::physical_runtime) durability_policy_basis: PhysicalWorkSemanticBasis,
    pub(in crate::physical_runtime) wal: PhysicalWalAppendPort,
    pub(in crate::physical_runtime) wal_barrier: PhysicalWalGroupBarrierPort,
    pub(in crate::physical_runtime) root_work: PhysicalRootPublicationWorkPort,
    pub(in crate::physical_runtime) format: AdmittedPhysicalRecordFormat,
    pub(in crate::physical_runtime) access: AdmittedRecordAccessPolicy,
    pub(in crate::physical_runtime) current_root: DurablePhysicalRootManifest,
    pub(in crate::physical_runtime) previous_root: Option<DurablePhysicalRootManifest>,
    pub(in crate::physical_runtime) displaced_artifacts: Vec<DisplacedArtifact>,
    pub(in crate::physical_runtime) recovering: bool,
    pub(in crate::physical_runtime) unresolved_retirements: Vec<RetirementRecord>,
    pub(in crate::physical_runtime) publication_retention: AdmittedPublicationRetention,
    pub(in crate::physical_runtime) free_space: DurableFreeSpaceManifestHeader,
    pub(in crate::physical_runtime) allocation_frontier: RecordAllocationFrontier,
    pub(in crate::physical_runtime) residue: RecordPublicationResidueObservation,
    pub(in crate::physical_runtime) frame_ports: RecordFramePorts,
    pub(in crate::physical_runtime) recovery_allocation: PhysicalRecoveryAllocationAdmission,
    pub(in crate::physical_runtime) generation: LifecycleGeneration,
    pub(in crate::physical_runtime) lifecycle: Arc<LifecycleState>,
}

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn submission(
        director: &Arc<Self>,
    ) -> PhysicalRecordSubmission {
        PhysicalRecordSubmission::new(Arc::downgrade(director))
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn certification_submission(
        director: &Arc<Self>,
    ) -> CertificationPhysicalRecordSubmission {
        CertificationPhysicalRecordSubmission::new(Self::submission(director))
    }

    pub(in crate::physical_runtime) fn require_release_certificate_for_attempt(
        &self,
        attempt: &PhysicalReclaimAttempt,
    ) -> Result<(), ReleaseCertificateCapacityDenial> {
        self.roots
            .root_owner
            .require_release_certificate_for_attempt(attempt)
    }

    pub(in crate::physical_runtime) fn reserve_release_certificate_capacity(
        &self,
        attempt: &PhysicalReclaimAttempt,
        key: worth_store_physical_format::ReleaseCustodyHeadKeyV1,
        needed_records: u16,
        worst_case_encoded_bytes: u32,
        head_charge: ReleaseHeadCapacityCharge,
    ) -> Result<ReleaseCertificateCapacityLease, ReleaseCertificateCapacityDenial> {
        self.roots.root_owner.reserve_release_certificate_capacity(
            attempt,
            key,
            needed_records,
            worst_case_encoded_bytes,
            head_charge,
        )
    }

    pub(in crate::physical_runtime) fn promote_blob_terminal(
        &self,
        claim: &mut PhysicalBlobSessionClaim,
    ) -> Result<(), PhysicalBlobTerminalAdmissionDenial> {
        self.roots.root_owner.promote_blob_terminal(claim)
    }

    pub(in crate::physical_runtime) fn admit_blob_reclaim(
        &self,
        claim: &mut PhysicalBlobSessionClaim,
        inspector: PhysicalProtectedRootObservation,
        displaced: &[DisplacedArtifact],
        occupied_attempts: &[[u8; 16]],
        recovered_reservations: Vec<PhysicalRecoveredOriginalDropNoDurableEffect>,
    ) -> Result<PhysicalReclaimAttempt, PhysicalBlobReclaimAdmissionDenial> {
        self.roots.root_owner.admit_blob_reclaim(
            claim,
            inspector,
            displaced,
            occupied_attempts,
            recovered_reservations,
        )
    }

    pub(in crate::physical_runtime) fn residue(&self) -> RecordPublicationResidueObservation {
        self.roots.residue
    }

    pub(in crate::physical_runtime) fn mutation_observation(&self) -> PhysicalMutationObservation {
        self.roots.mutations.observation()
    }

    pub(in crate::physical_runtime) fn pause_mutation_at(
        &self,
        checkpoint: PhysicalMutationCheckpoint,
    ) -> PhysicalMutationPauseGate {
        self.roots.mutations.pause_at(checkpoint)
    }
}
