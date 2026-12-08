use super::*;
use crate::physical_runtime::cache::generation_guard::{
    active_generation, can_admit_for_reuse, exceeds_seen_generations, frame_lookup_matches,
    ranges_overlap, GuardIdentity, GuardRange, ReuseBarrier,
};
use crate::physical_runtime::cache::key::{
    guard_generation, guard_range_from_extent as guard_range, physical_generation,
};
use crate::physical_runtime::cache::staging::{ArenaReuseBarrier, WritebackFenceDrainDenial};
use worth_store_physical_format::{
    ArenaExtentFrameIdentity, ExtentAllocationGeneration, ExtentArenaRange,
};

impl FrameStaging {
    /// `WritebackFenceDrain`: the only door that returns an arena range to
    /// allocator reuse. It fences new writeback claims overlapping `range`,
    /// refuses while any overlapping claim is in flight or any overlapping
    /// frame is pinned, claimed or not resident, then removes every
    /// overlapping frame (clean frames, and unpinned unclaimed dirty frames
    /// whose bytes the durable reuse barrier made obsolete, which are
    /// discarded rather than written) and records `next` as the range's
    /// generation, all under one pool lock. `next` must exceed every
    /// generation seen on an overlapping range.
    pub fn drain_writeback_fence(
        &self,
        range: ExtentArenaRange,
        barrier: ArenaReuseBarrier,
        next: ExtentAllocationGeneration,
    ) -> Result<ArenaExtentFrameIdentity, WritebackFenceDrainDenial> {
        let mut state = self.inner.lock();
        if !state.accepting {
            state.accounting.deny();
            return Err(WritebackFenceDrainDenial::PoolClosed);
        }
        let guard_barrier = match barrier {
            ArenaReuseBarrier::RetirementIncomplete => ReuseBarrier::RetirementIncomplete,
            ArenaReuseBarrier::CompletedRetirement => ReuseBarrier::CompletedRetirement,
            ArenaReuseBarrier::CancelUncovered => ReuseBarrier::CancelUncovered,
            ArenaReuseBarrier::CheckpointCoveredCancel => ReuseBarrier::CheckpointCoveredCancel,
        };
        let freed = guard_range(range);
        let overlapping = overlapping_coordinates(&state, freed);
        let in_flight: Vec<GuardRange> = overlapping
            .iter()
            .filter(|coordinate| {
                state
                    .frames
                    .get(coordinate)
                    .expect("occupied slot")
                    .writeback_claimed
            })
            .filter_map(|coordinate| arena_range(*coordinate).map(guard_range))
            .collect();
        let mut ledger = self.inner.cache.write_ledger();
        let seen = ledger.overlapping(freed);
        #[cfg(feature = "certification-test-authority")]
        let skip_barrier = M9_SKIP_BARRIER_INCOMPLETE.with(std::cell::Cell::get);
        #[cfg(not(feature = "certification-test-authority"))]
        let skip_barrier = false;
        #[cfg(feature = "certification-test-authority")]
        let skip_inflight = M10_SKIP_INFLIGHT_CHECK.with(std::cell::Cell::get);
        #[cfg(not(feature = "certification-test-authority"))]
        let skip_inflight = false;
        let eff_barrier = if skip_barrier {
            ReuseBarrier::CompletedRetirement
        } else {
            guard_barrier
        };
        let eff_inflight: &[GuardRange] = if skip_inflight { &[] } else { &in_flight };
        let admissible = can_admit_for_reuse(
            freed,
            eff_inflight,
            eff_barrier,
            &seen,
            guard_generation(next),
        );
        if !admissible
            && !skip_barrier
            && !matches!(
                guard_barrier,
                ReuseBarrier::CompletedRetirement | ReuseBarrier::CheckpointCoveredCancel
            )
        {
            state.accounting.deny();
            return Err(WritebackFenceDrainDenial::BarrierIncomplete(barrier));
        }
        if !admissible {
            state.accounting.deny();
            // A non-advancing generation is terminal: refuse it before any
            // fence, even while an overlapping writeback happens to be in
            // flight.
            if !exceeds_seen_generations(freed, &seen, guard_generation(next)) {
                return Err(WritebackFenceDrainDenial::GenerationNotAdvanced {
                    proposed: next,
                    active: physical_generation(active_generation(freed, &seen)),
                });
            }
            ledger.fence(range);
            return Err(WritebackFenceDrainDenial::WritebackInFlight {
                overlapping: u32::try_from(in_flight.len()).unwrap_or(u32::MAX),
            });
        }
        let artifact = RecordArtifactFile::ExtentArena {
            arena: range.arena().get(),
        };
        let busy = if state.frames.contains_artifact_alias(artifact) {
            Some(PhysicalResidencyDenial::ArtifactIdentityOccupied)
        } else {
            overlapping.iter().find_map(|coordinate| {
                let entry = state.frames.get(coordinate).expect("occupied slot");
                if skip_inflight && entry.writeback_claimed {
                    return None;
                }
                validate_drain_eviction(entry).err()
            })
        };
        if let Some(reason) = busy {
            ledger.fence(range);
            state.accounting.deny();
            return Err(WritebackFenceDrainDenial::FrameBusy(reason));
        }
        for coordinate in overlapping {
            let was_dirty = state
                .frames
                .get(&coordinate)
                .expect("validated frame")
                .dirty;
            let removed = state.frames.remove(&coordinate).expect("validated frame");
            state.accounting.remove_frame(removed.accounting_removal());
            if was_dirty {
                state.accounting.record_administrative_drain();
            }
        }
        ledger.advance_drained_range(range, next);
        self.inner.cache.detach_extent_range(range);

        Ok(ArenaExtentFrameIdentity::new(range, next))
    }

    /// `WritebackFenceDrain` for a cancelled copy obligation recovered across
    /// process reopen whose destination range remained reserved since open.
    ///
    /// When `covered_at` exceeds the range's active generation (e.g. a newer
    /// root published after reopen), this delegates to [`Self::drain_writeback_fence`].
    /// When the global reopen floor already covers `covered_at` without
    /// rewinding, this verifies zero in-flight writebacks and drains any
    /// residual frames while keeping the monotonic floor intact.
    pub fn drain_recovered_cancelled_fence(
        &self,
        range: ExtentArenaRange,
        barrier: ArenaReuseBarrier,
        covered_at: ExtentAllocationGeneration,
    ) -> Result<ArenaExtentFrameIdentity, WritebackFenceDrainDenial> {
        if barrier != ArenaReuseBarrier::CheckpointCoveredCancel {
            return Err(WritebackFenceDrainDenial::BarrierIncomplete(barrier));
        }
        let mut state = self.inner.lock();
        if !state.accepting {
            state.accounting.deny();
            return Err(WritebackFenceDrainDenial::PoolClosed);
        }
        let freed = guard_range(range);
        let mut ledger = self.inner.cache.write_ledger();
        let seen = ledger.overlapping(freed);
        if exceeds_seen_generations(freed, &seen, guard_generation(covered_at)) {
            drop(ledger);
            drop(state);
            return self.drain_writeback_fence(range, barrier, covered_at);
        }
        let active = physical_generation(active_generation(freed, &seen));
        let overlapping = overlapping_coordinates(&state, freed);
        let in_flight: Vec<GuardRange> = overlapping
            .iter()
            .filter(|coordinate| {
                state
                    .frames
                    .get(coordinate)
                    .expect("occupied slot")
                    .writeback_claimed
            })
            .filter_map(|coordinate| arena_range(*coordinate).map(guard_range))
            .collect();
        if !in_flight.is_empty() {
            state.accounting.deny();
            ledger.fence(range);
            return Err(WritebackFenceDrainDenial::WritebackInFlight {
                overlapping: u32::try_from(in_flight.len()).unwrap_or(u32::MAX),
            });
        }
        let artifact = RecordArtifactFile::ExtentArena {
            arena: range.arena().get(),
        };
        let busy = if state.frames.contains_artifact_alias(artifact) {
            Some(PhysicalResidencyDenial::ArtifactIdentityOccupied)
        } else {
            overlapping.iter().find_map(|coordinate| {
                validate_drain_eviction(state.frames.get(coordinate).expect("occupied slot")).err()
            })
        };
        if let Some(reason) = busy {
            ledger.fence(range);
            state.accounting.deny();
            return Err(WritebackFenceDrainDenial::FrameBusy(reason));
        }
        for coordinate in overlapping {
            let was_dirty = state
                .frames
                .get(&coordinate)
                .expect("validated frame")
                .dirty;
            let removed = state.frames.remove(&coordinate).expect("validated frame");
            state.accounting.remove_frame(removed.accounting_removal());
            if was_dirty {
                state.accounting.record_administrative_drain();
            }
        }
        ledger.clear_fence(range);
        self.inner.cache.detach_extent_range(range);

        Ok(ArenaExtentFrameIdentity::new(range, active))
    }

    /// Seeds the durable reopen frontier floor so post-reopen arena frames
    /// and active-generation queries never rewind below pre-crash barriers.
    pub fn seed_arena_generation_floor(&self, floor: ExtentAllocationGeneration) {
        let _staging = self.inner.lock();
        self.inner.cache.seed_generation_floor(floor);
    }

    /// The newest generation admitted on any range overlapping `range` in this
    /// incarnation, or [`ExtentAllocationGeneration::OPENED`].
    #[cfg(any(test, feature = "certification-test-authority"))]
    pub fn active_arena_generation(&self, range: ExtentArenaRange) -> ExtentAllocationGeneration {
        self.inner.cache.read_ledger().generation(range)
    }

    /// The allocation identity a resident arena frame carries.
    #[cfg(test)]
    pub fn arena_frame_identity(&self, key: PhysicalFrameKey) -> Option<ArenaExtentFrameIdentity> {
        let state = self.inner.lock();
        state
            .frames
            .get(&key.coordinate)?
            .arena_identity(key.coordinate)
    }

    /// Serves an arena frame only at the exact identity requested. A frame
    /// admitted under an older generation, or a request naming one, is refused.
    pub fn require_arena_frame_identity(
        &self,
        key: PhysicalFrameKey,
        expected: ArenaExtentFrameIdentity,
    ) -> Result<(), PhysicalResidencyDenial> {
        self.inner.validate_key(key)?;
        let mut state = self.inner.lock();
        let current = arena_range(key.coordinate).map(|range| {
            ArenaExtentFrameIdentity::new(range, self.inner.cache.read_ledger().generation(range))
        });
        let frame = state
            .frames
            .get(&key.coordinate)
            .map_or(current, |entry| entry.arena_identity(key.coordinate));
        let matches = match (frame, current) {
            (Some(frame), Some(current)) => {
                frame == current
                    && frame_lookup_matches(
                        guard_identity(frame),
                        guard_range(expected.range()),
                        guard_generation(expected.generation()),
                    )
            }
            _ => false,
        };
        #[cfg(feature = "certification-test-authority")]
        let skip_gen = M10_SKIP_STALE_GEN_CHECK.with(std::cell::Cell::get);
        #[cfg(not(feature = "certification-test-authority"))]
        let skip_gen = false;
        if matches || skip_gen {
            Ok(())
        } else {
            Err(PoolInner::deny(
                &mut state,
                PhysicalResidencyDenial::StaleArenaGeneration,
            ))
        }
    }
}

#[cfg(feature = "certification-test-authority")]
thread_local! {
    static M9_SKIP_BARRIER_INCOMPLETE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static M10_SKIP_INFLIGHT_CHECK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static M10_SKIP_STALE_GEN_CHECK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(feature = "certification-test-authority")]
pub fn certification_set_m9_skip_barrier_incomplete(skip: bool) {
    M9_SKIP_BARRIER_INCOMPLETE.with(|c| c.set(skip));
}

#[cfg(feature = "certification-test-authority")]
pub fn certification_set_m10_skip_inflight_check(skip: bool) {
    M10_SKIP_INFLIGHT_CHECK.with(|c| c.set(skip));
}

#[cfg(feature = "certification-test-authority")]
pub fn certification_set_m10_skip_stale_gen_check(skip: bool) {
    M10_SKIP_STALE_GEN_CHECK.with(|c| c.set(skip));
}

fn validate_drain_eviction(entry: &FrameEntry) -> Result<(), PhysicalResidencyDenial> {
    match &entry.state {
        FrameState::CandidateReserved => Err(PhysicalResidencyDenial::FrameIdentityOccupied),
        FrameState::Resident(_) if entry.pins != 0 => Err(PhysicalResidencyDenial::FramePinned),
        FrameState::Resident(_) if entry.writeback_claimed => {
            Err(PhysicalResidencyDenial::WriteBackFrameAlreadyClaimed)
        }
        // After a durable reuse barrier, unpinned unclaimed dirty frames hold
        // obsolete bytes for the retired/cancelled range and are discarded.
        FrameState::Resident(_) => Ok(()),
    }
}

fn overlapping_coordinates(state: &PoolState, freed: GuardRange) -> Vec<RecordFrameCoordinate> {
    (0..state.frames.slot_count())
        .filter_map(|slot| state.frames.coordinate_at(slot))
        .filter(|coordinate| {
            arena_range(*coordinate).is_some_and(|range| ranges_overlap(freed, guard_range(range)))
        })
        .collect()
}

const fn guard_identity(identity: ArenaExtentFrameIdentity) -> GuardIdentity {
    GuardIdentity {
        range: guard_range(identity.range()),
        generation: guard_generation(identity.generation()),
    }
}
