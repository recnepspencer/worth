pub(super) mod arena_allocation;
pub(super) mod candidate_synchronization;
pub(super) mod committed_liveness;
pub(super) mod committed_publication;
pub(super) mod committed_staging;
pub(super) mod root_candidate_execution;
pub(super) mod root_capture;
pub(super) mod root_preparation;
pub(super) mod root_progression;

#[cfg(feature = "certification-test-authority")]
use super::AtomicBool;
use super::{
    extent_copy, AdmittedPhysicalRecordFormat, AdmittedRecordAccessPolicy,
    CanonicalRecordMutationPort, PhysicalResidencyWorkPort, PhysicalStoreWorkRuntime,
    RecordAllocationFrontier, RecordPublicationResidueObservation,
};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use crate::physical_runtime::durability::{
    PhysicalCurrentRootOwner, PhysicalMutationIdempotencyRuntimeAuthority,
    PhysicalRootPublicationWorkPort, PhysicalWalAppendPort, PhysicalWalGroupBarrierPort,
};
use crate::physical_runtime::record_serving::{
    arena::SharedArenaAllocationOwner, lifecycle::record_lifecycle::RecordReaderLeaseFactory,
};
use crate::physical_runtime::{
    LifecycleGeneration, PhysicalDurabilityObservation, PhysicalMutationRuntimeOwner,
    PhysicalMutationSubmission, PhysicalSignalProfileIdentity, PhysicalWorkSemanticBasis,
};

pub(in crate::physical_runtime) struct RootStateOwner {
    pub(super) clock: worth_execution::MonotonicClock,
    pub(super) reader_factory: RecordReaderLeaseFactory,
    pub(super) runtime: Weak<PhysicalStoreWorkRuntime>,
    pub(super) mutation_identity: PhysicalMutationSubmission,
    pub(super) idempotency: PhysicalMutationIdempotencyRuntimeAuthority,
    pub(super) durability: PhysicalDurabilityObservation,
    pub(super) signal_profile: PhysicalSignalProfileIdentity,
    pub(super) security_basis: [u8; 32],
    pub(super) durability_policy_basis: PhysicalWorkSemanticBasis,
    pub(super) wal: PhysicalWalAppendPort,
    pub(super) wal_barrier: PhysicalWalGroupBarrierPort,
    pub(super) root_work: PhysicalRootPublicationWorkPort,
    pub(super) root_owner: PhysicalCurrentRootOwner,
    pub(super) residency: PhysicalResidencyWorkPort,
    pub(super) mutation: CanonicalRecordMutationPort,
    pub(super) generation: LifecycleGeneration,
    pub(super) format: AdmittedPhysicalRecordFormat,
    pub(super) access: AdmittedRecordAccessPolicy,
    pub(super) residue: RecordPublicationResidueObservation,
    pub(super) preparation: Mutex<RecordPreparationState>,
    pub(super) mutations: Arc<PhysicalMutationRuntimeOwner>,
    #[cfg(feature = "certification-test-authority")]
    pub(super) fail_next_committed_frame_write: AtomicBool,
    #[cfg(feature = "certification-test-authority")]
    pub(super) elapsed_deadline_span: std::sync::atomic::AtomicU64,
}

pub(super) struct RecordPreparationState {
    pub(super) allocation_frontier: RecordAllocationFrontier,
    pub(super) arenas: Option<SharedArenaAllocationOwner>,
    pub(super) recovered_retiring_arena: Option<worth_store_physical_format::ExtentArenaId>,
    pub(super) recovered_copy_destination: Option<extent_copy::SharedCopyDestination>,
}

mod wal_publication;

impl RootStateOwner {
    pub(super) fn lock_preparation(&self) -> MutexGuard<'_, RecordPreparationState> {
        self.preparation.lock().unwrap_or_else(|e| e.into_inner())
    }
}
