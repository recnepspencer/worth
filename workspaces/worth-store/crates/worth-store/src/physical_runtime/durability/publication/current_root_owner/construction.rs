//! Install root publication state and its exact bound live-allocation port.

use super::{
    blob_claim, certificate_capacity, CommittedOverlaySnapshot, PhysicalCurrentRootOwner,
    PhysicalCurrentRootState, PhysicalRootPublicationTransitionOwner, RetainedPhysicalRoot,
    ServingCheckpointCustody,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use worth_store_physical_format::{DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest};

impl PhysicalCurrentRootOwner {
    pub(in crate::physical_runtime) fn new(
        runtime: &Arc<crate::physical_runtime::instance::PhysicalStoreWorkRuntime>,
        serving_custody: ServingCheckpointCustody,
        current_root: DurablePhysicalRootManifest,
        previous_root: Option<DurablePhysicalRootManifest>,
        free_space: DurableFreeSpaceManifestHeader,
        read_protection: Arc<crate::physical_runtime::stability::RootProtectionRegistry>,
        publication: Arc<crate::physical_runtime::durability::PhysicalPublicationAdmission>,
        recovery_allocation: crate::physical_runtime::PhysicalRecoveryAllocationAdmission,
    ) -> Self {
        let ServingCheckpointCustody {
            origin,
            recovered,
            release_allocation,
            release_ledger,
        } = serving_custody;
        let blob_claim_capacity = read_protection.acquisition_capacity();
        let checkpoint_custody =
            certificate_capacity::CheckpointCustodyState::from_origin(origin, &current_root);
        let committed_snapshot = Arc::new(arc_swap::ArcSwap::from_pointee(
            CommittedOverlaySnapshot::from(current_root.clone()),
        ));
        let owner = Self {
            runtime_identity: runtime.submission.runtime_identity(),
            recovery_allocation,
            release_allocation,
            #[cfg(feature = "certification-test-authority")]
            capture_pause: Mutex::new(None),
            blob_claims: Arc::new(blob_claim::BlobClaimRegistry::new(blob_claim_capacity)),
            reclaim: Arc::new(Mutex::new(None)),
            committed_gates: Default::default(),
            read_protection,
            committed_snapshot: committed_snapshot.clone(),
            state: Arc::new(Mutex::new(PhysicalCurrentRootState {
                namespace_evidence:
                    crate::physical_runtime::PhysicalRootNamespaceDurabilityEvidence::ReopenedCurrentRoot {
                        root: current_root.root_cell(),
                    },
                durable_root: current_root.clone(),
                committed: Default::default(),
                superseded: Vec::new(),
                unpublished: Vec::new(),
                current_root,
                committed_snapshot,
                previous_root: previous_root.map(RetainedPhysicalRoot::from_manifest),
                free_space,
                checkpoint_custody,
                release_ledger,
                artifact_births: Default::default(),
            })),
            transition: PhysicalRootPublicationTransitionOwner::new(runtime),
            publication,
            rewrite_growth: Mutex::new(HashMap::new()),
            displaced: Mutex::new(HashMap::new()),
        };
        if let Some(recovered) = recovered {
            owner.install_recovered_checkpoint_custody(recovered);
        }
        owner
    }
}
