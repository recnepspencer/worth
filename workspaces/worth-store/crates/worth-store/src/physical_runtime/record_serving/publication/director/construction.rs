#[cfg(feature = "certification-test-authority")]
use super::{retirement, AtomicBool, AtomicU8};
use super::{
    retirement_lane, CanonicalRecordMutationPort, CanonicalRecordReadPort,
    PhysicalResidencyWorkPort, PhysicalStoreWorkRuntime, RecordPreparationState,
    RecordPublicationDirector, RecordPublicationFoundation,
};
use crate::physical_runtime::record_serving::residency::frame_loading::CanonicalFrameReadSource;
use std::sync::{Arc, Mutex};

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn new(
        runtime: &Arc<PhysicalStoreWorkRuntime>,
        planning_read: CanonicalRecordReadPort,
        mutation: CanonicalRecordMutationPort,
        foundation: RecordPublicationFoundation,
    ) -> Arc<Self> {
        let writeback = mutation.frame_writeback_port(foundation.frame_ports.clone());
        let displaced = foundation.displaced_artifacts.clone();
        let unresolved_retirements = foundation.unresolved_retirements.clone();
        let bootstrap_frame_ports = foundation.frame_ports.clone();
        let bootstrap_lifecycle = Arc::clone(&foundation.lifecycle);
        let root_owner = crate::physical_runtime::durability::PhysicalCurrentRootOwner::new(
            runtime,
            foundation.serving_custody,
            foundation.current_root.clone(),
            foundation.previous_root,
            foundation.free_space.clone(),
            foundation.read_protection,
            foundation.publication_retention.into_admission(),
            foundation.recovery_allocation,
        );
        for charge in &displaced {
            root_owner.restore_displaced(charge.source_root, charge.artifact, charge.bytes);
        }
        for record in foundation.unresolved_retirements {
            if displaced
                .iter()
                .any(|charge| charge.artifact == record.artifact)
            {
                continue;
            }
            root_owner.restore_displaced(record.source_root, record.artifact, record.bytes);
        }
        foundation
            .wal
            .bind_publication_admission(root_owner.publication_admission());
        let director = Arc::new_cyclic(|director| Self {
            clock: runtime.clock().clone(),
            reader_factory: foundation.reader_factory,
            runtime: Arc::downgrade(runtime),
            mutation_identity: runtime.submission.mutation_submission(),
            idempotency: foundation.idempotency,
            durability: foundation.durability,
            signal_profile: foundation.signal_profile,
            security_basis: foundation.security_basis,
            durability_policy_basis: foundation.durability_policy_basis,
            wal: foundation.wal,
            wal_barrier: foundation.wal_barrier,
            root_work: foundation.root_work,
            root_owner,
            residency: PhysicalResidencyWorkPort::new(
                foundation.frame_ports,
                CanonicalFrameReadSource::new(planning_read),
                writeback,
                foundation.lifecycle,
            ),
            mutation,
            generation: foundation.generation,
            format: foundation.format,
            access: foundation.access,
            residue: foundation.residue,
            preparation: Mutex::new(RecordPreparationState {
                allocation_frontier: foundation.allocation_frontier,
                arenas: None,
                recovered_retiring_arena: None,
                recovered_copy_destination: None,
            }),
            retirement_owner: retirement_lane::RetirementLane::default(),
            retirement_release: Mutex::new(None),
            arena_evacuation: Mutex::new(None),
            extent_copy: Mutex::new(None),
            copy_obligation: Mutex::new(None),
            selected_pin_carry: Mutex::new(None),
            superseded_inline: Default::default(),
            sealed_repack: Default::default(),
            covering_witness: Default::default(),
            mutations: crate::physical_runtime::PhysicalMutationRuntimeOwner::new(director.clone()),
            #[cfg(feature = "certification-test-authority")]
            retirement_intent_gate: retirement::RetirementIntentGate::new(),
            #[cfg(feature = "certification-test-authority")]
            retirement_kill_seam: AtomicU8::new(0),
            #[cfg(feature = "certification-test-authority")]
            retirement_kill_arrived: std::sync::Arc::new(AtomicBool::new(false)),
            #[cfg(feature = "certification-test-authority")]
            stop_before_retirement_delete: AtomicBool::new(false),
            #[cfg(feature = "certification-test-authority")]
            stop_after_retirement_delete: AtomicBool::new(false),
            #[cfg(feature = "certification-test-authority")]
            fail_next_committed_frame_write: AtomicBool::new(false),
            #[cfg(feature = "certification-test-authority")]
            elapsed_deadline_span: std::sync::atomic::AtomicU64::new(0),
        });
        if director
            .seed_extent_release(&unresolved_retirements)
            .is_err()
        {
            runtime.health.revoke();
        }
        if director
            .seed_extent_copy(
                &displaced,
                runtime.executor.record_serving_media(),
                &bootstrap_frame_ports,
                bootstrap_lifecycle,
                foundation.recovering,
            )
            .is_err()
        {
            runtime.health.revoke();
        }
        director
    }
}
