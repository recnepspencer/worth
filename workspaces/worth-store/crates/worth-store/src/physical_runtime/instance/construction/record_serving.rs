use std::sync::Arc;

use crate::physical_runtime::durability::{
    PhysicalCheckpointCaptureFoundation, PhysicalCheckpointRuntimeOwner,
    PhysicalCheckpointWorkPort, PhysicalRootPublicationWorkPort, PhysicalWalAppendPort,
    PhysicalWalGroupBarrierPort, PhysicalWalReclamationFoundation, PhysicalWalReclamationOwner,
};
use crate::physical_runtime::record_serving::{
    CanonicalRecordMutationPort, CanonicalRecordReadPort, RecordAllocationFrontier,
    RecordPublicationDirector, RecordPublicationFoundation, RecordServingState,
};
use crate::physical_runtime::{LifecycleGeneration, PhysicalSignalProfileIdentity};

use super::super::durability_bootstrap::ReopenedPhysicalDurabilityOwners;
use super::work_runtime::InstalledPhysicalWorkRuntime;

pub(super) struct PhysicalRecordServingAssembly {
    state: RecordServingState,
    serving_custody: crate::physical_runtime::durability::ServingCheckpointCustody,
    allocation: RecordAllocationFrontier,
    frame_ports: crate::physical_runtime::record_serving::RecordFramePorts,
    recovery_allocation: crate::physical_runtime::PhysicalRecoveryAllocationAdmission,
    generation: LifecycleGeneration,
    signal_profile: PhysicalSignalProfileIdentity,
    lifecycle: Arc<crate::physical_runtime::lifecycle::LifecycleState>,
}

pub(super) struct InstalledPhysicalRecordServing {
    pub(super) format: crate::physical_runtime::record_serving::AdmittedPhysicalRecordFormat,
    pub(super) access: crate::physical_runtime::record_serving::AdmittedRecordAccessPolicy,
    pub(super) publication: Arc<RecordPublicationDirector>,
    pub(super) checkpoint: Arc<PhysicalCheckpointRuntimeOwner>,
    pub(super) root_protocol_counters: crate::physical_runtime::RootProtocolRouteCounters,
}

impl PhysicalRecordServingAssembly {
    pub(super) fn new(
        state: RecordServingState,
        serving_custody: crate::physical_runtime::durability::ServingCheckpointCustody,
        allocation: RecordAllocationFrontier,
        frame_ports: crate::physical_runtime::record_serving::RecordFramePorts,
        recovery_allocation: crate::physical_runtime::PhysicalRecoveryAllocationAdmission,
        generation: LifecycleGeneration,
        signal_profile: PhysicalSignalProfileIdentity,
        lifecycle: Arc<crate::physical_runtime::lifecycle::LifecycleState>,
    ) -> Self {
        Self {
            state,
            serving_custody,
            allocation,
            frame_ports,
            recovery_allocation,
            generation,
            signal_profile,
            lifecycle,
        }
    }

    pub(super) fn install(
        self,
        work: &InstalledPhysicalWorkRuntime,
        durability: &ReopenedPhysicalDurabilityOwners,
        record_owner: &crate::physical_runtime::record_serving::RecordServingOwner,
        read_protection: Arc<crate::physical_runtime::stability::RootProtectionRegistry>,
        publication_retention: crate::physical_runtime::record_serving::AdmittedPublicationRetention,
        recovering: bool,
    ) -> InstalledPhysicalRecordServing {
        #[cfg(feature = "certification-test-authority")]
        work.runtime
            .executor
            .bind_frame_cache(self.frame_ports.frame_cache());
        let read = CanonicalRecordReadPort::new(
            &work.runtime,
            self.generation,
            work.admission,
            work.dispatch.clone(),
            Arc::clone(&work.record_work),
        );
        let mutation = CanonicalRecordMutationPort::new(
            &work.runtime,
            self.generation,
            work.admission,
            work.dispatch.clone(),
            Arc::clone(&work.record_work),
        );
        let wal = PhysicalWalAppendPort::new(
            &work.runtime,
            self.generation,
            work.admission,
            work.dispatch.clone(),
            Arc::clone(&work.record_work),
            durability.wal.clone(),
            durability.durability.grouping_authority(),
            durability.durability.idempotency_authority(),
            durability.durability.observation(),
        );
        let wal_barrier = PhysicalWalGroupBarrierPort::new(
            &work.runtime,
            self.generation,
            work.admission,
            work.dispatch.clone(),
            Arc::clone(&work.record_work),
            durability.durability.observation(),
            durability.wal.clone(),
        );
        let checkpoint_work = PhysicalCheckpointWorkPort::new(
            &work.runtime,
            self.generation,
            work.admission,
            work.dispatch.clone(),
            Arc::clone(&work.record_work),
        );
        let root_work = PhysicalRootPublicationWorkPort::new(
            &work.runtime,
            self.generation,
            work.admission,
            work.dispatch.clone(),
            Arc::clone(&work.record_work),
        );
        let reclamation = PhysicalWalReclamationOwner::new(PhysicalWalReclamationFoundation::new(
            &work.runtime,
            self.generation,
            work.admission,
            work.dispatch.clone(),
            Arc::clone(&work.record_work),
            durability.wal.clone(),
        ));
        // Reclaim windows start at the root that created each segment generation.
        let birth_roots = self.state.prior_roots.clone();
        // Durable pins restore against the prior roots open already loaded.
        read_protection
            .pins()
            .stage_prior_roots(self.state.prior_roots, recovering);
        let publication = RecordPublicationDirector::new(
            &work.runtime,
            read,
            mutation,
            RecordPublicationFoundation {
                serving_custody: self.serving_custody,
                reader_factory: record_owner.reader_factory(),
                read_protection,
                idempotency: durability.durability.idempotency_authority(),
                durability: durability.durability.observation(),
                signal_profile: self.signal_profile,
                security_basis: work.record_work.custody().identity().stable_fingerprint(),
                durability_policy_basis: work.record_work.durability_policy_basis(),
                wal: wal.clone(),
                wal_barrier,
                root_work,
                format: self.state.format,
                access: self.state.access,
                current_root: self.state.current_root,
                previous_root: self.state.previous_root,
                displaced_artifacts: self.state.displaced_artifacts,
                unresolved_retirements: durability.unresolved_retirements.clone(),
                publication_retention,
                recovering,
                free_space: self.state.free_space,
                allocation_frontier: self.allocation,
                residue: self.state.publication_residue,
                frame_ports: self.frame_ports.clone(),
                recovery_allocation: self.recovery_allocation,
                generation: self.generation,
                lifecycle: self.lifecycle,
            },
        );
        publication.seed_artifact_births(&birth_roots);
        drop(birth_roots);
        let checkpoint = PhysicalCheckpointRuntimeOwner::new(
            PhysicalCheckpointCaptureFoundation {
                publication: Arc::clone(&publication),
                wal,
                binding_compaction: durability.durability.binding_compaction_authority(),
                frames: self.frame_ports,
                work: checkpoint_work,
                durability: durability.durability.observation(),
                reclamation,
                selected_checkpoint_sequence: durability.selected_checkpoint_sequence,
                selected_checkpoint_basis: durability.selected_checkpoint_basis,
            },
            &work.runtime,
        );
        InstalledPhysicalRecordServing {
            format: self.state.format,
            access: self.state.access,
            publication,
            checkpoint,
            root_protocol_counters: self.state.root_protocol_counters,
        }
    }
}
