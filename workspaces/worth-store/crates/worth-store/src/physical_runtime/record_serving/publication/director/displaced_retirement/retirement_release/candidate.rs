use super::*;
use crate::physical_runtime::durability::{PhysicalRootPublicationIdentity, RetiredArtifact};
use crate::physical_runtime::record_serving::planning::rebased_root::{
    plan_arena_forget, plan_retirement_release, RetirementRootPlanningContext,
};
use worth_store_physical_format::RecordArtifactFile;

use crate::physical_runtime::record_serving::{
    frames::publication_artifacts::PublicationRecordArtifacts,
    publication::write_root_candidate_artifacts, PreparedPhysicalRootCandidate,
};

impl RecordPublicationDirector {
    pub(in super::super::super) fn prepare_extent_release(
        &self,
        displaced: DisplacedArtifact,
    ) -> Result<(), PhysicalRetirementDenial> {
        let roots = &self.roots;
        if matches!(displaced.artifact, RetiredArtifact::Segment { .. }) {
            return Err(PhysicalRetirementDenial::Retained);
        }
        let runtime = roots
            .runtime
            .upgrade()
            .ok_or(PhysicalRetirementDenial::Unresolved)?;
        let (operation, pending) = self.roots.reserve_release_operation()?;
        if let Some(denial) = roots
            .root_owner
            .blocked_retirement_release(&displaced, &pending)
        {
            return Err(denial);
        }
        if let RetiredArtifact::Extent { range, .. } = displaced.artifact {
            let preparation = roots.lock_preparation();
            if let Some(owner) = &preparation.arenas {
                owner
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .preflight_release(range)
                    .map_err(arena_release_denial)?;
            }
        }
        let (source, free) = roots.root_owner.snapshot();
        let allocation = roots.allocate_extent_release(&free)?;
        let publication = super::super::super::super::append::next_nonzero_random()
            .map_err(|_| PhysicalRetirementDenial::WalPlan)?;
        let (plan, free) = plan_release(
            roots,
            &runtime,
            &allocation,
            &source,
            &free,
            displaced.artifact,
            publication,
        )?;
        let growth_bytes = plan
            .retained_metadata_bytes()
            .ok_or(PhysicalRetirementDenial::WalPlan)?;
        let release = RetirementReleaseProjection::new(
            source.generation(),
            plan.generation,
            Sha256::digest(&plan.root_bytes).into(),
            growth_bytes,
            publication,
        )
        .ok_or(PhysicalRetirementDenial::WalPlan)?;
        let intent = encode_retirement(
            displaced.artifact,
            false,
            displaced.source_root,
            displaced.bytes,
            Some(release),
        );
        let identity = PhysicalRootPublicationIdentity::from_retirement(
            roots.durability.policy_identity(),
            operation,
            release,
            Sha256::digest(&intent).into(),
            publication,
        )
        .ok_or(PhysicalRetirementDenial::WalPlan)?;
        let transition = self.begin_release_candidate(identity, &source)?;
        let growth = roots
            .root_owner
            .publication_admission()
            .reserve_retained_bytes(growth_bytes)
            .map_err(|_| PhysicalRetirementDenial::Waiting)?;
        let mut state = self.retirement.lock_pending_release();
        if state.is_some() {
            return Err(PhysicalRetirementDenial::Unresolved);
        }
        if let RetiredArtifact::Arena { arena, .. } = displaced.artifact {
            self.expose_arena_retirement(arena)?;
        }
        *state = Some(PendingRetirementRelease {
            displaced,
            release,
            pending: Some(pending),
            intent,
            growth: Some(growth),
            growth_bytes,
            progress: ReleaseProgress::Prepared(ReleaseCandidate {
                source,
                free,
                plan,
                transition,
                allocation,
                retry: None,
            }),
        });
        Ok(())
    }
    pub(super) fn publish_extent_release(
        &self,
        mut candidate: ReleaseCandidate,
        receipt: DurableMaintenanceReceipt,
    ) -> Result<(), PhysicalRetirementDenial> {
        let (_, release, wal_digest) = candidate
            .transition
            .identity()
            .retirement_basis()
            .ok_or(PhysicalRetirementDenial::WalPlan)?;
        let candidate_digest: [u8; 32] = Sha256::digest(&candidate.plan.root_bytes).into();
        if wal_digest != receipt.payload_digest()
            || release.candidate_digest() != candidate_digest
            || release.source_generation() != candidate.source.generation()
            || release.candidate_generation() != candidate.plan.generation
            || candidate.plan.retained_metadata_bytes() != Some(release.metadata_bytes())
        {
            return Err(PhysicalRetirementDenial::WalPlan);
        }
        let frames = candidate
            .plan
            .root_candidate_frame_set()
            .map_err(|_| PhysicalRetirementDenial::WalPlan)?;
        let mut residency = self
            .roots
            .residency
            .begin_candidate_publication(&candidate.allocation, frames)
            .map_err(|_| PhysicalRetirementDenial::Waiting)?;
        candidate.transition.mark_effect_started();
        let artifacts = match &candidate.retry {
            Some(scope) => {
                PublicationRecordArtifacts::retirement_retry(&self.roots.mutation, scope)
            }
            None => PublicationRecordArtifacts::new(&self.roots.mutation),
        };
        let written = write_root_candidate_artifacts(&artifacts, candidate.plan, &mut residency)
            .map_err(|_| PhysicalRetirementDenial::Delete)?;
        residency
            .require_complete()
            .map_err(|_| PhysicalRetirementDenial::Delete)?;
        drop(residency);
        #[cfg(feature = "certification-test-authority")]
        self.pause_retirement_kill(3);
        let root_candidate = PreparedPhysicalRootCandidate::new(
            candidate.source,
            candidate.free,
            written.plan,
            written.artifacts,
        );
        let durable = crate::physical_runtime::durability::publish_retirement_candidate(
            root_candidate,
            candidate.transition,
            receipt,
            &self.roots.root_work,
        )?;
        #[cfg(any(test, feature = "certification-test-authority"))]
        let root_gen = release.candidate_generation();
        self.roots
            .root_owner
            .advance_retirement_root(durable, self.roots.format.declaration())?;
        #[cfg(any(test, feature = "certification-test-authority"))]
        crate::physical_runtime::barrier_trace::record_physical_barrier(
            crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::FreeSpaceRootPublished {
                arena: 0,
                offset: 0,
                length: 0,
                root_generation: root_gen,
            },
        );
        #[cfg(feature = "certification-test-authority")]
        self.pause_retirement_kill(4);
        Ok(())
    }
    pub(super) fn begin_release_candidate(
        &self,
        identity: PhysicalRootPublicationIdentity,
        source: &DurablePhysicalRootManifest,
    ) -> Result<PhysicalRootPublicationTransition, PhysicalRetirementDenial> {
        // Root publication over the committed root first publishes every
        // WAL-first delta; the committed root itself does not change. A
        // root may never stack on deltas that did not reach media.
        self.publish_committed_chain()
            .map_err(|_| PhysicalRetirementDenial::Unresolved)?;
        self.roots
            .root_owner
            .begin(identity, source.clone())
            .map_err(|_| PhysicalRetirementDenial::Waiting)
    }
}

pub(super) fn arena_release_denial(denial: ArenaAllocationDenial) -> PhysicalRetirementDenial {
    match denial {
        ArenaAllocationDenial::RangeBudget { .. } => PhysicalRetirementDenial::ArenaIndexCapacity,
        ArenaAllocationDenial::Capacity => PhysicalRetirementDenial::ArenaCapacity,
        ArenaAllocationDenial::InvalidGeometry
        | ArenaAllocationDenial::Overlap
        | ArenaAllocationDenial::StaleReservation => PhysicalRetirementDenial::ArenaReleaseInvalid,
        ArenaAllocationDenial::EvacuationBusy => PhysicalRetirementDenial::Waiting,
    }
}

impl super::super::super::root_state::RootStateOwner {
    pub(in super::super::super) fn reserve_release_operation(
        &self,
    ) -> Result<
        (
            crate::physical_runtime::PhysicalMutationIdentity,
            PendingPublicationLease,
        ),
        PhysicalRetirementDenial,
    > {
        let reserved = self
            .mutation_identity
            .reserve_mutation_identity()
            .map_err(|_| PhysicalRetirementDenial::Waiting)?;
        let operation = crate::physical_runtime::PhysicalMutationIdentity::from_reserved_operation(
            reserved.identity(),
        );
        let pending = self
            .root_owner
            .register_pending_publication(operation)
            .map_err(|_| PhysicalRetirementDenial::Waiting)?;
        Ok((operation, pending))
    }

    pub(in super::super::super) fn allocate_extent_release(
        &self,
        free: &DurableFreeSpaceManifestHeader,
    ) -> Result<
        crate::physical_runtime::cache::staging::ForegroundWriteAllocationGrant,
        PhysicalRetirementDenial,
    > {
        let height = free.root().map_or(0, |root| u64::from(root.level()));
        let bytes = u64::from(self.format.declaration().page_size().bytes())
            .checked_mul(6 * (height + 1) + 8)
            .and_then(NonZeroU64::new)
            .ok_or(PhysicalRetirementDenial::Waiting)?;
        self.residency
            .begin_foreground_write_operation(bytes)
            .map_err(|_| PhysicalRetirementDenial::Waiting)
    }
}

pub(super) fn plan_release(
    roots: &super::super::super::root_state::RootStateOwner,
    runtime: &super::super::super::PhysicalStoreWorkRuntime,
    allocation: &crate::physical_runtime::cache::staging::ForegroundWriteAllocationGrant,
    source: &DurablePhysicalRootManifest,
    free: &DurableFreeSpaceManifestHeader,
    artifact: RetiredArtifact,
    publication: u64,
) -> Result<(PublicationPlan, DurableFreeSpaceManifestHeader), PhysicalRetirementDenial> {
    let context = RetirementRootPlanningContext {
        allocation,
        residency: roots.residency.clone(),
        format: roots.format,
        access: roots.access,
        media: runtime.executor.record_serving_media(),
        current_root: source,
        current_free: free,
    };
    let candidate = RecordArtifactFile::CatalogCandidate { publication };
    match artifact {
        RetiredArtifact::Extent { range, .. } => plan_retirement_release(context, range, candidate),
        RetiredArtifact::Arena { arena, .. } => plan_arena_forget(
            context,
            worth_store_physical_format::ExtentArenaId::new(arena)
                .ok_or(PhysicalRetirementDenial::WalPlan)?,
            candidate,
        ),
        RetiredArtifact::Segment { .. } => return Err(PhysicalRetirementDenial::WalPlan),
    }
    .map_err(|_| PhysicalRetirementDenial::WalPlan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocator_index_pressure_is_not_an_admission_wait_or_invalid_range() {
        assert_eq!(
            arena_release_denial(ArenaAllocationDenial::RangeBudget {
                required: 4,
                maximum: 3,
            }),
            PhysicalRetirementDenial::ArenaIndexCapacity
        );
        assert_eq!(
            arena_release_denial(ArenaAllocationDenial::Capacity),
            PhysicalRetirementDenial::ArenaCapacity
        );
        for invalid in [
            ArenaAllocationDenial::InvalidGeometry,
            ArenaAllocationDenial::Overlap,
            ArenaAllocationDenial::StaleReservation,
        ] {
            assert_eq!(
                arena_release_denial(invalid),
                PhysicalRetirementDenial::ArenaReleaseInvalid
            );
        }
        assert_eq!(
            arena_release_denial(ArenaAllocationDenial::EvacuationBusy),
            PhysicalRetirementDenial::Waiting
        );
    }
}
