//! Observation and weak submission handles that carry no media ownership.
use super::super::super::{
    lifecycle::record_observation::PhysicalRecordObserver, PhysicalRecordSubmission,
    PhysicalResidencyObservation, PhysicalScopedAllocationAdmission,
    RecordPublicationResidueObservation,
};
use super::{PhysicalStoreInstanceParts, ServingPhysicalRuntime};
use crate::physical_runtime::{
    artifact_family::PhysicalArtifactFamilyRegistry, instance::PhysicalWorkLifecycle,
    media_ownership::PhysicalMediaObserver, LifecycleGeneration, PhysicalCheckpointSubmission,
    PhysicalDurabilityObservation, PhysicalMutationObservation, PhysicalReadProtectionObserver,
    PhysicalRecoveryJournalCounters, PhysicalWorkExecution, ResidentAdmissionCounters,
    RootProtocolRouteCounters,
};
use std::sync::Arc;

pub(super) struct ServingObservations {
    pub(super) artifact_families: PhysicalArtifactFamilyRegistry,
    pub(super) work_lifecycle: PhysicalWorkLifecycle,
    pub(super) execution: PhysicalWorkExecution,
    pub(super) generation: LifecycleGeneration,
    pub(super) signal_bindings: Arc<crate::physical_runtime::PhysicalSignalAspectBindingSet>,
    pub(super) recovery: Arc<crate::physical_runtime::work::PhysicalEffectRecoveryInventory>,
    root_protocol_counters: RootProtocolRouteCounters,
    read_protection: PhysicalReadProtectionObserver,
    durability: PhysicalDurabilityObservation,
    residency: PhysicalResidencyObservation,
    lifecycle: Arc<crate::physical_runtime::lifecycle::LifecycleState>,
    observation_lifecycle: crate::physical_runtime::resource_lifecycle::ResourceLifecycle,
    record_counters: Arc<super::super::record_lifecycle::RecordServingCounterCells>,
    initial_root_generation: u64,
    publication_residue: RecordPublicationResidueObservation,
}

impl ServingObservations {
    pub(super) fn new(parts: &PhysicalStoreInstanceParts) -> Self {
        debug_assert_eq!(
            parts.core.runtime_identity(),
            parts.durability.runtime_identity()
        );
        let generation = parts.core.lifecycle_generation();
        let runtime = &parts.work_runtime;
        Self {
            artifact_families: parts.artifact_families.clone(),
            work_lifecycle: PhysicalWorkLifecycle::new(runtime, parts.work_admission),
            execution: crate::physical_runtime::instance::PhysicalStoreWorkRuntime::execution(
                runtime, generation,
            ),
            generation,
            signal_bindings: runtime.readiness.bindings(),
            recovery: runtime.recovery.clone(),
            root_protocol_counters: parts.root_protocol_counters,
            read_protection: parts.read_protection.observer(),
            durability: parts.durability.observation(),
            residency: parts.residency.observation(generation),
            lifecycle: parts.core.lifecycle_state(),
            observation_lifecycle: parts.core.observation_lifecycle(),
            record_counters: parts.record_owner.observer(),
            initial_root_generation: parts.publication.current_root().generation(),
            publication_residue: parts.publication.residue(),
        }
    }
}

impl ServingPhysicalRuntime {
    /// Live activity and resident byte totals for canonical serving frames.
    pub fn cache_stats(&self) -> crate::physical_runtime::FrameCacheStats {
        self.allocation_ports.frame_cache().stats()
    }

    pub fn durability_observation(&self) -> PhysicalDurabilityObservation {
        self.observations.durability
    }

    pub fn observed_staging_residue(&self) -> bool {
        self.publication_residue().staging_catalog_candidate()
    }

    pub fn observed_non_authoritative_residue(&self) -> bool {
        !self.publication_residue().is_empty()
    }

    pub fn publication_residue(&self) -> RecordPublicationResidueObservation {
        self.observations.publication_residue
    }

    pub fn physical_mutation_observation(&self) -> PhysicalMutationObservation {
        self.admit_parts().map_or_else(
            |_| PhysicalMutationObservation::new([0; 11]),
            |parts| parts.publication.mutation_observation(),
        )
    }

    pub fn media_counters(&self) -> worth_store_physical_backend::MediaCounterSnapshot {
        self.media.counters()
    }

    pub fn media_counter_observer(&self) -> worth_store_physical_backend::MediaCounterObserver {
        self.media.counter_observer()
    }

    pub fn physical_recovery_journal_counters(&self) -> PhysicalRecoveryJournalCounters {
        self.admit_parts().map_or_else(
            |_| Default::default(),
            |parts| parts.work_runtime.executor.recovery_journal_counters(),
        )
    }

    pub const fn root_protocol_counters(&self) -> RootProtocolRouteCounters {
        self.observations.root_protocol_counters
    }

    pub fn resident_admission_counters(&self) -> ResidentAdmissionCounters {
        self.allocation_ports.resident_integrity_counters()
    }

    pub fn residency_observation(&self) -> PhysicalResidencyObservation {
        self.admit_parts()
            .map_or(self.observations.residency, |parts| {
                parts.residency.observation(self.observations.generation)
            })
    }

    pub fn physical_allocations(&self) -> PhysicalScopedAllocationAdmission<'_> {
        PhysicalScopedAllocationAdmission::new(
            &self.allocation_ports,
            self.identity,
            self.observations.generation,
        )
        .fenced(&self.fence)
    }

    pub fn read_protection_observer(&self) -> PhysicalReadProtectionObserver {
        self.observations.read_protection.clone()
    }

    pub fn record_submission(&self) -> PhysicalRecordSubmission {
        self.records.clone()
    }

    pub fn checkpoints(&self) -> PhysicalCheckpointSubmission {
        self.checkpoints.clone()
    }

    pub fn observer(&self) -> PhysicalRecordObserver {
        let observations = &self.observations;
        let generation = self
            .admit_parts()
            .map_or(observations.initial_root_generation, |parts| {
                parts.publication.current_root().generation()
            });
        let media = PhysicalMediaObserver::for_record_serving(
            self.runtime_identity(),
            self.store_identity(),
            self.media.mutation_owner(),
            self.media.profile().clone(),
            self.media.counter_observer(),
            observations.lifecycle.clone(),
            observations.observation_lifecycle.acquire_observation(),
        );
        PhysicalRecordObserver::new(
            media,
            observations.record_counters.clone(),
            self.format,
            generation,
            observations.publication_residue,
        )
    }
}
