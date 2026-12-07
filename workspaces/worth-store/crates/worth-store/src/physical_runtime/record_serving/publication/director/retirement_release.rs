use super::RecordPublicationDirector;
use crate::physical_runtime::durability::{
    encode_retirement, DisplacedArtifact, DurableMaintenanceReceipt, PendingPublicationLease,
    PhysicalRetirementDenial, PhysicalRootPublicationTransition, RetainedByteLease,
    RetirementReleaseProjection, ScheduledMaintenanceDenial,
};
use crate::physical_runtime::record_serving::arena::ArenaAllocationDenial;
use crate::physical_runtime::record_serving::publication::PublicationPlan;
use sha2::{Digest, Sha256};
use std::num::NonZeroU64;
use worth_store_physical_format::{DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest};

mod preparation;
mod publication;
mod resume;

pub(super) struct PendingRetirementRelease {
    displaced: DisplacedArtifact,
    release: RetirementReleaseProjection,
    pending: Option<PendingPublicationLease>,
    intent: Vec<u8>,
    growth: Option<RetainedByteLease>,
    growth_bytes: u64,
    progress: ReleaseProgress,
}

enum ReleaseProgress {
    Recovered(crate::physical_runtime::PhysicalMutationIdentity),
    Prepared(ReleaseCandidate),
    IntentDurable(ReleaseCandidate, DurableMaintenanceReceipt),
    RootPublished {
        allocator_update: bool,
    },
    /// `reuse` is the range's next allocation generation, read from the
    /// durable free-space root and completion record; `drained` records that
    /// `WritebackFenceDrain` already admitted it at that generation.
    CompletionDurable {
        allocator_update: bool,
        reuse: worth_store_physical_format::ExtentAllocationGeneration,
        drained: bool,
    },
    InspectionRequired,
}

struct ReleaseCandidate {
    source: DurablePhysicalRootManifest,
    free: DurableFreeSpaceManifestHeader,
    plan: PublicationPlan,
    transition: PhysicalRootPublicationTransition,
    allocation: worth_store_buffer_pool::ForegroundWriteAllocationGrant,
    retry: Option<crate::physical_runtime::record_serving::RetirementCandidateRetryScope>,
}

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn has_pending_extent_release(&self) -> bool {
        self.retirement_release
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    pub(super) fn pending_extent_release_bytes(&self) -> Option<u64> {
        self.retirement_release
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|pending| pending.displaced.bytes)
    }

    pub(super) fn commit_extent_release_intent(
        &self,
    ) -> Result<DisplacedArtifact, PhysicalRetirementDenial> {
        let mut pending = self
            .retirement_release
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let state = pending.as_mut().ok_or(PhysicalRetirementDenial::Absent)?;
        if let ReleaseProgress::Recovered(operation) = state.progress
            && let Err(denial) = self.resume_extent_release(state, operation)
        {
            if denial != PhysicalRetirementDenial::Waiting {
                state.progress = ReleaseProgress::InspectionRequired;
                if let Some(runtime) = self.runtime.upgrade() {
                    runtime.health.revoke();
                }
            }
            return Err(denial);
        }
        if matches!(state.progress, ReleaseProgress::InspectionRequired) {
            return Err(PhysicalRetirementDenial::WalWrite);
        }
        if matches!(state.progress, ReleaseProgress::Prepared(_)) {
            let result = if matches!(&state.progress, ReleaseProgress::Prepared(candidate) if candidate.retry.is_some())
            {
                self.wal
                    .synchronize_retained_maintenance_intent(&state.intent)
            } else {
                self.wal.append_scheduled_maintenance_receipt(&state.intent)
            };
            let receipt = match result {
                Ok(receipt) => receipt,
                Err(denial @ ScheduledMaintenanceDenial::NotStarted(_)) => {
                    return Err(maintenance_denial(denial));
                }
                Err(ScheduledMaintenanceDenial::WrittenAwaitingBarrier { interval }) => {
                    if let Some(growth) = state.growth.take() {
                        growth.seal();
                        self.root_owner
                            .publication_admission()
                            .note_sealed_publication(interval.0, interval.1, state.growth_bytes);
                    }
                    return Err(PhysicalRetirementDenial::Waiting);
                }
                Err(denial) => {
                    if let Some(growth) = state.growth.take() {
                        growth.seal();
                    }
                    state.progress = ReleaseProgress::InspectionRequired;
                    if let Some(runtime) = self.runtime.upgrade() {
                        runtime.health.revoke();
                    }
                    return Err(maintenance_denial(denial));
                }
            };
            if let Some(growth) = state.growth.take() {
                growth.seal();
                let (segment, generation, ..) = receipt.interval();
                self.root_owner
                    .publication_admission()
                    .note_sealed_publication(segment, generation, state.growth_bytes);
            }
            let ReleaseProgress::Prepared(candidate) =
                std::mem::replace(&mut state.progress, ReleaseProgress::InspectionRequired)
            else {
                unreachable!("the retirement mutex owns the exact preparation");
            };
            state.progress = ReleaseProgress::IntentDurable(candidate, receipt);
            #[cfg(any(test, feature = "certification-test-authority"))]
            if let crate::physical_runtime::durability::RetiredArtifact::Extent { range, .. } =
                state.displaced.artifact
            {
                crate::physical_runtime::barrier_trace::record_physical_barrier(
                    crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::ReclaimIntentDurable {
                        arena: range.arena().get(),
                        offset: range.offset(),
                        length: range.length(),
                        source_root: state.release.source_generation(),
                        candidate_root: state.release.candidate_generation(),
                    },
                );
            }
        }
        Ok(state.displaced)
    }

    pub(super) fn finish_extent_release(
        &self,
        displaced: DisplacedArtifact,
    ) -> Result<(), PhysicalRetirementDenial> {
        let mut pending = self
            .retirement_release
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let state = pending.as_mut().ok_or(PhysicalRetirementDenial::Absent)?;
        if state.displaced != displaced {
            return Err(PhysicalRetirementDenial::Retained);
        }
        let lease = state
            .pending
            .as_ref()
            .ok_or(PhysicalRetirementDenial::Unresolved)?;
        if let Some(denial) = self
            .root_owner
            .blocked_retirement_release(&displaced, lease)
        {
            return Err(denial);
        }
        match std::mem::replace(&mut state.progress, ReleaseProgress::InspectionRequired) {
            ReleaseProgress::IntentDurable(candidate, receipt) => {
                // This process published the free-space root, so it alone
                // returns the range after completion and the fence drain.
                let plan = crate::reclamation_plan_validator::resume_release(
                    crate::reclamation_plan_validator::ReleaseBarrier::IntentDurable,
                );
                if plan.publish_free_space
                    && let Err(denial) = self.publish_extent_release(candidate, receipt)
                {
                    if let Some(runtime) = self.runtime.upgrade() {
                        runtime.health.revoke();
                    }
                    return Err(denial);
                }
                if plan.record_completion {
                    state.progress = ReleaseProgress::RootPublished {
                        allocator_update: plan.admit_to_allocator,
                    };
                }
            }
            ReleaseProgress::RootPublished { allocator_update } => {
                state.progress = ReleaseProgress::RootPublished { allocator_update };
            }
            progress @ ReleaseProgress::CompletionDurable { .. } => {
                state.progress = progress;
            }
            other => {
                state.progress = other;
                return Err(PhysicalRetirementDenial::Unresolved);
            }
        }
        if let ReleaseProgress::RootPublished { allocator_update } = state.progress {
            if let crate::physical_runtime::durability::RetiredArtifact::Arena { arena, .. } =
                displaced.artifact
            {
                self.forget_published_arena(arena)?;
                self.delete_displaced(displaced.artifact)?;
            }
            let completion = encode_retirement(
                displaced.artifact,
                true,
                displaced.source_root,
                displaced.bytes,
                Some(state.release),
            );
            let receipt = self
                .wal
                .append_scheduled_maintenance_receipt(&completion)
                .map_err(maintenance_denial)?;
            let reuse =
                worth_store_physical_format::ExtentAllocationGeneration::at_durable_barrier(
                    state.release.candidate_generation(),
                    receipt.interval().2,
                )
                .ok_or(PhysicalRetirementDenial::WalPlan)?;
            state.progress = ReleaseProgress::CompletionDurable {
                allocator_update,
                reuse,
                drained: false,
            };
            #[cfg(any(test, feature = "certification-test-authority"))]
            if let crate::physical_runtime::durability::RetiredArtifact::Extent { range, .. } =
                displaced.artifact
            {
                crate::physical_runtime::barrier_trace::record_physical_barrier(
                    crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::ReclaimCompleteDurable {
                        arena: range.arena().get(),
                        offset: range.offset(),
                        length: range.length(),
                        root_generation: reuse.root_publication_generation(),
                        fence_seq: reuse.extent_fence_seq(),
                    },
                );
            }
        }
        if let ReleaseProgress::CompletionDurable {
            allocator_update: true,
            reuse,
            drained,
        } = &mut state.progress
            && let crate::physical_runtime::durability::RetiredArtifact::Extent { range, .. } =
                displaced.artifact
        {
            if !*drained {
                self.residency
                    .drain_writeback_fence(
                        range,
                        worth_store_buffer_pool::ArenaReuseBarrier::CompletedRetirement,
                        *reuse,
                    )
                    .map_err(drain_denial)?;
                *drained = true;
            }
            self.admit_completed_extent_release(range)?;
            #[cfg(any(test, feature = "certification-test-authority"))]
            crate::physical_runtime::barrier_trace::record_physical_barrier(
                crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::ExtentAdmittedToAllocator {
                    arena: range.arena().get(),
                    offset: range.offset(),
                    length: range.length(),
                    root_generation: reuse.root_publication_generation(),
                    fence_seq: reuse.extent_fence_seq(),
                },
            );
        }
        self.root_owner.complete_displaced(displaced.artifact);
        // Dropping this lease admits ordinary publication only after completion
        // and the allocator's corresponding durable release have both settled.
        state.pending.take();
        pending.take();
        Ok(())
    }

    /// Barrier 4: only after durable completion and `WritebackFenceDrain`.
    fn admit_completed_extent_release(
        &self,
        range: worth_store_physical_format::ExtentArenaRange,
    ) -> Result<(), PhysicalRetirementDenial> {
        let preparation = self.preparation.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(owner) = &preparation.arenas {
            owner
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .admit_durable_release(range)
                .map_err(arena_release_denial)?;
        }
        Ok(())
    }
}

impl Drop for PendingRetirementRelease {
    fn drop(&mut self) {
        if let Some(lease) = self.pending.take() {
            lease.retain_unresolved();
        }
    }
}

fn maintenance_denial(denial: ScheduledMaintenanceDenial) -> PhysicalRetirementDenial {
    match denial {
        ScheduledMaintenanceDenial::NotStarted(_) => PhysicalRetirementDenial::Waiting,
        ScheduledMaintenanceDenial::WrittenAwaitingBarrier { .. } => {
            PhysicalRetirementDenial::Waiting
        }
        ScheduledMaintenanceDenial::Write => PhysicalRetirementDenial::WalWrite,
        ScheduledMaintenanceDenial::Sync => PhysicalRetirementDenial::WalSync,
        ScheduledMaintenanceDenial::Finish => PhysicalRetirementDenial::WalFinish,
    }
}

/// In-flight writebacks and busy frames clear on their own; a generation that
/// does not advance means the durable barrier sequence regressed.
fn drain_denial(
    denial: worth_store_buffer_pool::WritebackFenceDrainDenial,
) -> PhysicalRetirementDenial {
    use worth_store_buffer_pool::WritebackFenceDrainDenial as Denial;
    match denial {
        Denial::PoolClosed | Denial::WritebackInFlight { .. } | Denial::FrameBusy(_) => {
            PhysicalRetirementDenial::Waiting
        }
        Denial::BarrierIncomplete(_) | Denial::GenerationNotAdvanced { .. } => {
            PhysicalRetirementDenial::ArenaReleaseInvalid
        }
    }
}

fn arena_release_denial(denial: ArenaAllocationDenial) -> PhysicalRetirementDenial {
    match denial {
        ArenaAllocationDenial::RangeBudget { .. } => PhysicalRetirementDenial::ArenaIndexCapacity,
        ArenaAllocationDenial::Capacity => PhysicalRetirementDenial::ArenaCapacity,
        ArenaAllocationDenial::InvalidGeometry
        | ArenaAllocationDenial::Overlap
        | ArenaAllocationDenial::StaleReservation => PhysicalRetirementDenial::ArenaReleaseInvalid,
        ArenaAllocationDenial::EvacuationBusy => PhysicalRetirementDenial::Waiting,
    }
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
