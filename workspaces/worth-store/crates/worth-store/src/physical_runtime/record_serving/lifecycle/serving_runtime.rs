use std::sync::{Arc, Mutex};

use crate::physical_runtime::{
    instance::{PhysicalStoreInstanceFoundation, PhysicalStoreInstanceParts},
    shutdown::ShutdownFence,
    RuntimeIdentity,
};
use worth_store_physical_format::store_namespace::StableStoreIdentity;

mod blob_claim;
mod committed_backlog;
pub use committed_backlog::{CommittedBacklogDrainLease, PhysicalCommittedBacklogFailure};
mod evacuation;
pub use evacuation::{PhysicalArenaEvacuationPass, PhysicalArenaEvacuationPassEnd};
mod maintenance_checkpoint;
mod maintenance_run;
mod repack;
pub use repack::{
    PhysicalSealedPageRepackPass, PhysicalSealedPageRepackPassEnd, PhysicalSealedRepackCandidate,
    PhysicalSealedRepackCeiling, PhysicalSealedRepackSelection,
};
#[cfg(feature = "certification-test-authority")]
#[path = "serving_runtime/certification/mod.rs"]
mod certification;
#[cfg(feature = "certification-test-authority")]
pub use certification::CertificationRetirementPause;
mod observations;
use observations::ServingObservations;
mod ordered_journals;
mod physical_work;
mod record_reader;
mod resources;
use resources::ServingParts;
mod recovery;
mod retirement;
mod root_pins;
mod scrub;
mod shutdown;
mod signal_overlay;
pub use signal_overlay::{VolatileOverlayHead, VolatileOverlayPageKey};
mod signal_overlay_reclaim;
mod terminal_head_retirement;

pub struct ServingPhysicalRuntime {
    journal_registry: worth_store_ordered_journal::facade::OrderedJournalRegistry,
    journal_growth: std::sync::Arc<crate::physical_runtime::ordered_journal::JournalGrowthTally>,
    scrub: Mutex<Option<crate::physical_runtime::integrity::PhysicalIntegrityScrubOwner>>,
    signal_overlay_publication: std::sync::atomic::AtomicBool,
    blob_declarations: std::sync::Mutex<()>,
    blob_index_publications: std::sync::Mutex<()>,
    ordered_journals: std::sync::Arc<
        std::sync::Mutex<crate::physical_runtime::ordered_journal::OrderedJournalState>,
    >,
    anchored_records:
        std::sync::Arc<std::sync::Mutex<crate::physical_runtime::AnchoredRecordState>>,
    anchored_membership: std::sync::Mutex<crate::physical_runtime::AnchoredMembershipCache>,
    parts: arc_swap::ArcSwapOption<PhysicalStoreInstanceParts>,
    fence: Arc<ShutdownFence>,
    media: Arc<worth_store_physical_backend::QualifiedFilesystemMedia>,
    clock: worth_execution::MonotonicClock,
    identity: RuntimeIdentity,
    budget: crate::physical_runtime::StorageBudgetEnvelope,
    format: super::super::AdmittedPhysicalRecordFormat,
    access: super::super::AdmittedRecordAccessPolicy,
    closeout: Mutex<shutdown::ServingCloseout>,
    observations: ServingObservations,
    root_protection: Arc<crate::physical_runtime::stability::RootProtectionRegistry>,
    allocation_ports: super::super::RecordFramePorts,
    records: super::super::PhysicalRecordSubmission,
    checkpoints: crate::physical_runtime::PhysicalCheckpointSubmission,
}

impl ServingPhysicalRuntime {
    pub(in crate::physical_runtime::record_serving) fn from_admission(
        foundation: PhysicalStoreInstanceFoundation,
        journal_registry: worth_store_ordered_journal::facade::OrderedJournalRegistry,
        recovery: Option<&mut crate::physical_runtime::recovery::RecoveryOpen>,
    ) -> Result<Self, super::super::RecordServingAdmissionInspectionRequired> {
        match PhysicalStoreInstanceParts::from_record_admission(foundation, recovery) {
            Ok(parts) => {
                let journals =
                    crate::physical_runtime::ordered_journal::OrderedJournalState::default();
                let fence = Arc::new(ShutdownFence::new());
                let records =
                    super::super::RecordPublicationDirector::submission(&parts.publication);
                let checkpoints =
                    crate::physical_runtime::durability::PhysicalCheckpointRuntimeOwner::submission(
                        &parts.checkpoint,
                    );
                let serving = Self {
                    observations: ServingObservations::new(&parts),
                    root_protection: parts.read_protection.registry(),
                    allocation_ports: parts.residency.ports().clone(),
                    records: records.fenced(&fence),
                    checkpoints: checkpoints.fenced(&fence),
                    journal_registry,
                    media: parts.work_runtime.executor.shared_media(),
                    clock: parts.core.clock().clone(),
                    identity: parts.core.runtime_identity(),
                    budget: parts.core.storage_budget(),
                    format: parts.format,
                    access: parts.access,
                    fence,
                    closeout: Mutex::new(shutdown::ServingCloseout::default()),
                    scrub: Mutex::new(Some(
                        crate::physical_runtime::integrity::PhysicalIntegrityScrubOwner::new(),
                    )),
                    signal_overlay_publication: std::sync::atomic::AtomicBool::new(false),
                    blob_declarations: std::sync::Mutex::new(()),
                    blob_index_publications: std::sync::Mutex::new(()),
                    journal_growth: journals.growth.clone(),
                    ordered_journals: std::sync::Arc::new(std::sync::Mutex::new(journals)),
                    anchored_records: std::sync::Arc::new(
                        std::sync::Mutex::new(Default::default()),
                    ),
                    anchored_membership: std::sync::Mutex::new(Default::default()),
                    parts: arc_swap::ArcSwapOption::from_pointee(parts),
                };
                // Durable pins are restored before any retirement can run.
                serving.restore_root_pins();
                Ok(serving)
            }
            Err(failure) => {
                let (identity, terminal, cause) = failure.abort();
                Err(super::super::RecordServingAdmissionInspectionRequired::new(
                    identity,
                    terminal,
                    super::super::RecordBootstrapFailure::WorkRuntimeConstruction(cause),
                ))
            }
        }
    }

    /// Live read registrations and durable root pins of this runtime.
    pub(in crate::physical_runtime) fn root_protection(
        &self,
    ) -> std::sync::Arc<crate::physical_runtime::stability::RootProtectionRegistry> {
        self.root_protection.clone()
    }

    pub(in crate::physical_runtime) fn monotonic_clock(&self) -> &worth_execution::MonotonicClock {
        &self.clock
    }

    pub const fn runtime_identity(&self) -> RuntimeIdentity {
        self.identity
    }

    /// The coupled storage budget validated when this runtime was admitted.
    pub const fn storage_budget(&self) -> crate::physical_runtime::StorageBudgetEnvelope {
        self.budget
    }

    pub fn store_identity(&self) -> StableStoreIdentity {
        self.media.store_identity()
    }

    pub(in crate::physical_runtime) fn maximum_inline_record_bytes(&self) -> u32 {
        self.format.declaration().page_size().bytes()
    }

    /// Serializes publication plus derived-index catch-up. A second blob
    /// cannot advance the latest-publication watermark past an unindexed one.
    pub(in crate::physical_runtime) fn lock_blob_index_publication(
        &self,
    ) -> std::sync::MutexGuard<'_, ()> {
        self.blob_index_publications
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(in crate::physical_runtime) fn maximum_layout_node_bytes(
        &self,
        placement: crate::physical_runtime::AdmittedRecordPlacementPolicy,
    ) -> usize {
        crate::physical_runtime::record_serving::planning::batch_placement::maximum_inline_payload_bytes(
            self.format,
            placement,
        ) as usize
    }

    pub(in crate::physical_runtime) fn registered_btree_family(
        &self,
        family: worth_store_physical_format::DurableArtifactFamilyId,
    ) -> Result<
        crate::physical_runtime::artifact_family::RegisteredDerivedFamily,
        crate::physical_runtime::artifact_family::RegisteredFamilyDenial,
    > {
        self.observations.artifact_families.btree(family)
    }

    /// Reports installed owners only after this serving Store has been built.
    /// A health denial does not erase an installed owner from this inventory.
    pub const fn installed_capabilities(
        &self,
    ) -> crate::physical_runtime::InstalledCapabilityStatus {
        crate::physical_runtime::InstalledCapabilityStatus::record_serving_with_layouts()
    }

    /// Borrows the real Store-owned blob ingest and selected-read paths.
    pub fn blobs(
        &self,
    ) -> Result<
        crate::physical_runtime::PhysicalBlobFacade<'_>,
        crate::physical_runtime::BlobFacadeDenial,
    > {
        let parts = self
            .admit_parts()
            .map_err(crate::physical_runtime::BlobFacadeDenial::Shutdown)?;
        if parts.work_runtime.health.requires_inspection() {
            return Err(crate::physical_runtime::BlobFacadeDenial::ServingRequiresInspection);
        }
        Ok(crate::physical_runtime::PhysicalBlobFacade::new(self))
    }

    /// Borrows the home's anchored records: named values replaced whole, one
    /// generation at a time.
    pub fn anchored_records(
        &self,
    ) -> Result<
        crate::physical_runtime::AnchoredRecords<'_>,
        crate::physical_runtime::AnchoredRecordsDenial,
    > {
        let parts = self
            .admit_parts()
            .map_err(crate::physical_runtime::AnchoredRecordsDenial::Shutdown)?;
        if parts.work_runtime.health.requires_inspection() {
            return Err(crate::physical_runtime::AnchoredRecordsDenial::ServingRequiresInspection);
        }
        Ok(crate::physical_runtime::AnchoredRecords::new(self))
    }

    pub(in crate::physical_runtime) fn anchored_publication_owner(
        &self,
    ) -> std::sync::Arc<std::sync::Mutex<crate::physical_runtime::AnchoredRecordState>> {
        self.anchored_records.clone()
    }

    /// The verified member tables of current anchored values. Held only to
    /// look up or replace one entry, never across I/O.
    pub(in crate::physical_runtime) fn anchored_membership_cache(
        &self,
    ) -> std::sync::MutexGuard<'_, crate::physical_runtime::AnchoredMembershipCache> {
        self.anchored_membership
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The record access policy this runtime admits batches under.
    pub(in crate::physical_runtime) const fn record_access_policy(
        &self,
    ) -> crate::physical_runtime::record_serving::AdmittedRecordAccessPolicy {
        self.access
    }

    /// Captures a protected selected root and opens Store-owned derived-index access.
    pub fn layouts(
        &self,
    ) -> Result<
        crate::physical_runtime::PhysicalLayoutAccess<'_>,
        crate::physical_runtime::PhysicalLayoutDenial,
    > {
        let parts = self.admit_parts().map_err(|_| {
            crate::physical_runtime::PhysicalLayoutDenial::RootProtection(
                crate::physical_runtime::PhysicalReadProtectionDenial::Revoked,
            )
        })?;
        if parts.work_runtime.health.requires_inspection() {
            return Err(crate::physical_runtime::PhysicalLayoutDenial::ServingRequiresInspection);
        }
        crate::physical_runtime::PhysicalLayoutAccess::from_serving(self)
    }

    /// Serializes the selected object check with durable declaration append.
    /// The selected C5 root, not this mutex, remains the durable claim.
    pub(in crate::physical_runtime) fn lock_blob_declaration(
        &self,
    ) -> std::sync::MutexGuard<'_, ()> {
        self.blob_declarations
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Releases only this completed append's reloadable data frames. Other
    /// warm records are not collateral victims of streaming blob ingest.
    pub(in crate::physical_runtime) fn release_blob_ingest_clean_frames(
        &self,
        coordinates: &[worth_store_physical_format::RecordFrameCoordinate],
    ) -> u64 {
        let Ok(_operation) = self.fence.enter_op() else {
            return 0;
        };
        self.allocation_ports
            .invalidate_completed_clean_frames(coordinates)
    }

    pub(in crate::physical_runtime) fn selected_completed_checkpoint(
        &self,
    ) -> Option<crate::physical_runtime::durability::CompletedDurableCheckpointWitness> {
        self.admit_parts()
            .ok()?
            .checkpoint
            .selected_completed_checkpoint()
    }

    /// Installs a bounded production C4 pause at one physical mutation seam.
    ///
    /// The gate controls scheduling of the ordinary mutation worker; it does
    /// not mint an alternate publication or residency authority.
    pub fn pause_physical_mutation_at(
        &self,
        checkpoint: crate::physical_runtime::production::PhysicalMutationCheckpoint,
    ) -> crate::physical_runtime::production::PhysicalMutationPauseGate {
        self.admit_parts()
            .expect("a pause requires serving")
            .publication
            .pause_mutation_at(checkpoint)
    }

    /// Installs a bounded production C4 pause at one checkpoint effect seam.
    pub fn pause_physical_checkpoint_at(
        &self,
        step: crate::physical_runtime::production::PhysicalCheckpointStep,
    ) -> crate::physical_runtime::production::PhysicalCheckpointPauseGate {
        self.admit_parts()
            .expect("a pause requires serving")
            .checkpoint
            .pause_at(step)
    }
}
