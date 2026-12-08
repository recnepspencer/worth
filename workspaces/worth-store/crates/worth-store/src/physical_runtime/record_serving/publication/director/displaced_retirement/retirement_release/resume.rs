use super::*;
use crate::physical_runtime::integrity::resident_admission::{
    free_space::admit_resident_free_space_header, root_manifest::project_loaded_root_manifest,
};
use crate::physical_runtime::record_serving::{
    access::manifest_routing::ManifestDiscoveryCounterSnapshot,
    frames::record_frame_reader::RecordFrameReader, planning::free_space_routing::FreeSpaceReader,
    RetirementCandidateRetryScope,
};
use worth_store_physical_format::integrity::{PhysicalArtifactScope, PhysicalByteRange};
use worth_store_physical_format::{
    DurableArtifactCrc32c, FreeSpaceHeaderScopeIdentity, FreeSpaceKey, PhysicalGeneration,
    PhysicalTreeIdentity, RecordArtifactFile,
};

use crate::physical_runtime::durability::{
    PhysicalRootPublicationIdentity, RetiredArtifact, RetirementRecord,
};
use crate::reclamation_plan_validator::{resume_release, ReleaseBarrier};

impl RecordPublicationDirector {
    /// Recovery installs the durable obligation before ordinary publishers can
    /// acquire a lease. It does not turn replayed bytes into a write receipt.
    pub(in super::super::super) fn seed_extent_release(
        &self,
        records: &[RetirementRecord],
    ) -> Result<(), PhysicalRetirementDenial> {
        let mut records = records.iter().filter(|record| {
            matches!(
                record.artifact,
                RetiredArtifact::Extent { .. } | RetiredArtifact::Arena { .. }
            )
        });
        let Some(record) = records.next() else {
            return Ok(());
        };
        if records.next().is_some() {
            return Err(PhysicalRetirementDenial::Unresolved);
        }
        let release = record.release.ok_or(PhysicalRetirementDenial::WalPlan)?;
        let (operation, pending) = self.roots.reserve_release_operation()?;
        let displaced = DisplacedArtifact {
            source_root: record.source_root,
            artifact: record.artifact,
            bytes: record.bytes,
        };
        if !self.roots.root_owner.claim_recovered_retirement(displaced) {
            return Err(PhysicalRetirementDenial::WalPlan);
        }
        let intent = encode_retirement(
            record.artifact,
            false,
            record.source_root,
            record.bytes,
            Some(release),
        );
        if let RetiredArtifact::Arena { arena, .. } = record.artifact {
            self.roots.lock_preparation().recovered_retiring_arena = Some(
                worth_store_physical_format::ExtentArenaId::new(arena)
                    .ok_or(PhysicalRetirementDenial::WalPlan)?,
            );
        }
        *self.retirement.lock_pending_release() = Some(PendingRetirementRelease {
            displaced,
            release,
            pending: Some(pending),
            intent,
            growth: None,
            growth_bytes: 0,
            progress: ReleaseProgress::Recovered(operation),
        });
        Ok(())
    }

    pub(super) fn resume_extent_release(
        &self,
        state: &mut PendingRetirementRelease,
        operation: crate::physical_runtime::PhysicalMutationIdentity,
    ) -> Result<(), PhysicalRetirementDenial> {
        let (source, free) = self.roots.root_owner.snapshot();
        let allocation = self.roots.allocate_extent_release(&free)?;
        if source.generation() >= state.release.candidate_generation() {
            self.verify_released_root(state, &allocation)?;
            // Bootstrap already loaded the published free index; the range may
            // even have been reused since. The verified resume plan never
            // releases it a second time (`M9`).
            let plan = resume_release(ReleaseBarrier::FreeSpacePublished);
            if plan.publish_free_space || !plan.record_completion {
                return Err(PhysicalRetirementDenial::WalPlan);
            }
            #[cfg(any(test, feature = "certification-test-authority"))]
            let allocator_update =
                if crate::physical_runtime::barrier_trace::m9_force_resume_double_free() {
                    true
                } else {
                    plan.admit_to_allocator
                };
            #[cfg(not(any(test, feature = "certification-test-authority")))]
            let allocator_update = plan.admit_to_allocator;
            #[cfg(any(test, feature = "certification-test-authority"))]
            crate::physical_runtime::barrier_trace::record_physical_barrier(
                crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::RecoveryStage {
                    stage: "fsroot_already_published".to_owned(),
                    root_generation: source.generation(),
                },
            );
            state.progress = ReleaseProgress::RootPublished { allocator_update };
            return Ok(());
        }
        if source.generation() != state.release.source_generation() {
            return Err(PhysicalRetirementDenial::WalPlan);
        }
        let runtime = self
            .roots
            .runtime
            .upgrade()
            .ok_or(PhysicalRetirementDenial::Unresolved)?;
        let publication = state.release.publication();
        let (plan, free) = super::candidate::plan_release(
            &self.roots,
            &runtime,
            &allocation,
            &source,
            &free,
            state.displaced.artifact,
            publication,
        )?;
        if plan.retained_metadata_bytes() != Some(state.release.metadata_bytes()) {
            return Err(PhysicalRetirementDenial::WalPlan);
        }
        let retry = RetirementCandidateRetryScope::admit(state.release, source.generation(), &plan)
            .ok_or(PhysicalRetirementDenial::WalPlan)?;
        let identity = PhysicalRootPublicationIdentity::from_retirement(
            self.roots.durability.policy_identity(),
            operation,
            state.release,
            Sha256::digest(&state.intent).into(),
            publication,
        )
        .ok_or(PhysicalRetirementDenial::WalPlan)?;
        let transition = self.begin_release_candidate(identity, &source)?;
        state.progress = ReleaseProgress::Prepared(ReleaseCandidate {
            source,
            free,
            plan,
            transition,
            allocation,
            retry: Some(retry),
        });
        Ok(())
    }
}

impl RecordPublicationDirector {
    pub(super) fn verify_released_root(
        &self,
        state: &PendingRetirementRelease,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
    ) -> Result<(), PhysicalRetirementDenial> {
        let fail = |_| PhysicalRetirementDenial::WalPlan;
        let generation = state.release.candidate_generation();
        let reader = RecordFrameReader::serving(self.roots.residency.clone());
        let root_bytes = reader
            .load_bounded(
                allocation,
                RecordArtifactFile::RootManifest { generation },
                worth_store_physical_format::MAXIMUM_ROOT_MANIFEST_FRAME_BYTES as u32,
            )
            .map_err(fail)?;
        if <[u8; 32]>::from(Sha256::digest(&*root_bytes)) != state.release.candidate_digest() {
            return Err(PhysicalRetirementDenial::WalPlan);
        }
        let context = self.roots.residency.resident_admission_context();
        let root = project_loaded_root_manifest(
            root_bytes.lease(),
            self.roots.residency.store_identity(),
            self.roots.format.declaration(),
            generation,
            context.clone(),
        )
        .map_err(|_| PhysicalRetirementDenial::WalPlan)?;
        let bytes = reader
            .load_bounded(
                allocation,
                RecordArtifactFile::FreeSpaceManifest { generation },
                216,
            )
            .map_err(fail)?;
        let identity = FreeSpaceHeaderScopeIdentity::new(
            PhysicalGeneration::from_raw(generation)
                .map_err(|_| PhysicalRetirementDenial::WalPlan)?,
            PhysicalTreeIdentity::new(root.tree_identity())
                .ok_or(PhysicalRetirementDenial::WalPlan)?,
            root.free_space_root(),
            DurableArtifactCrc32c::new(root.free_space_checksum()),
        );
        let scope = PhysicalArtifactScope::free_space_header(
            self.roots.residency.store_identity(),
            self.roots.format.declaration(),
            identity,
            PhysicalByteRange::new(0, bytes.len() as u64)
                .map_err(|_| PhysicalRetirementDenial::WalPlan)?,
        );
        let admitted = admit_resident_free_space_header(bytes.lease(), scope, context.clone())
            .map_err(|_| PhysicalRetirementDenial::WalPlan)?;
        let (header, format) = admitted
            .with_owner_decoder(context, |view| view.project_header(u16::MAX))
            .map_err(|_| PhysicalRetirementDenial::WalPlan)?
            .map_err(|_| PhysicalRetirementDenial::WalPlan)?;
        if format != self.roots.format.declaration() {
            return Err(PhysicalRetirementDenial::WalPlan);
        }
        let reader = FreeSpaceReader::serving(
            self.roots.residency.clone(),
            self.roots.format,
            self.roots.access,
            &header,
        );
        if let RetiredArtifact::Arena { arena, .. } = state.displaced.artifact {
            let arena = worth_store_physical_format::ExtentArenaId::new(arena)
                .ok_or(PhysicalRetirementDenial::WalPlan)?;
            let prior = reader
                .floor(
                    allocation,
                    FreeSpaceKey::arena(arena, u64::MAX),
                    &mut ManifestDiscoveryCounterSnapshot::default(),
                )
                .map_err(|_| PhysicalRetirementDenial::WalPlan)?;
            if prior
                .and_then(|entry| entry.arena_free_range())
                .is_some_and(|range| range.arena() == arena)
            {
                return Err(PhysicalRetirementDenial::WalPlan);
            }
            return Ok(());
        }
        let RetiredArtifact::Extent { range, .. } = state.displaced.artifact else {
            return Err(PhysicalRetirementDenial::WalPlan);
        };
        let entry = reader
            .floor(
                allocation,
                FreeSpaceKey::arena(range.arena(), range.offset()),
                &mut ManifestDiscoveryCounterSnapshot::default(),
            )
            .map_err(|_| PhysicalRetirementDenial::WalPlan)?
            .ok_or(PhysicalRetirementDenial::WalPlan)?;
        let released = entry
            .arena_free_range()
            .ok_or(PhysicalRetirementDenial::WalPlan)?;
        if released.arena() != range.arena()
            || released.offset() > range.offset()
            || released.end() < range.end()
            || entry.generation() <= state.displaced.source_root
            || entry.generation() > generation
        {
            return Err(PhysicalRetirementDenial::WalPlan);
        }
        Ok(())
    }
}
