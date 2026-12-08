//! Byte-range generation ledger backed directly by the Verus-verified
//! `generation_guard` overlap and reuse-admission predicates.

use std::collections::BTreeMap;

use worth_store_physical_format::{ExtentAllocationGeneration, ExtentArenaRange};

use super::generation_guard::{
    active_generation, can_admit_for_reuse, generation_precedes, ranges_overlap, GuardGeneration,
    GuardIdentity, GuardRange, ReuseBarrier,
};
use super::key::{guard_generation, guard_range_from_extent, physical_generation};
use super::{FrameCacheDenial, FrameKey};

/// Disjoint byte-range intervals per `(arena, offset)` plus a monotonic reopen
/// floor. Advancing any overlapping range carves older intervals and coalesces
/// adjacent equal-generation intervals so split/coalesced extent reuse stays
/// sound (`Law 17`) while keeping interval count bounded.
#[derive(Debug)]
pub(super) struct ExtentGenerationLedger {
    floor: GuardGeneration,
    seen: BTreeMap<(u64, u64), (u64, GuardGeneration)>,
}

impl Default for ExtentGenerationLedger {
    fn default() -> Self {
        Self {
            floor: GuardGeneration { root: 0, seq: 0 },
            seen: BTreeMap::new(),
        }
    }
}

impl ExtentGenerationLedger {
    /// Seeds a durable reopen floor so extent lookups never rewind below `floor`.
    /// Returns `true` when the floor strictly advanced.
    pub(super) fn seed_floor(&mut self, floor: ExtentAllocationGeneration) -> bool {
        let next = guard_generation(floor);
        if generation_precedes(self.floor, next) {
            self.floor = next;
            self.seen
                .retain(|_, (_, generation)| generation_precedes(next, *generation));
            true
        } else {
            false
        }
    }

    /// Validates that `key`'s declared generation matches the active generation
    /// across its entire extent byte range.
    pub(super) fn check_key(&self, key: FrameKey) -> Result<(), FrameCacheDenial> {
        let Some(range) = key.extent_range() else {
            return Ok(());
        };
        let current = self.generation(range);
        if key.matches_generation(current) {
            Ok(())
        } else {
            Err(FrameCacheDenial::GenerationMismatch {
                current,
                requested: key.generation(),
            })
        }
    }

    pub(super) fn generation(&self, range: ExtentArenaRange) -> ExtentAllocationGeneration {
        let range = guard_range_from_extent(range);
        physical_generation(active_generation(range, &self.overlapping(range)))
    }

    /// Admits `new_generation` across `range` after verifying the Verus reuse
    /// predicate (`can_admit_for_reuse`). Returns `Ok(true)` when the ledger
    /// advanced (callers must detach overlapping cached frames), `Ok(false)` on
    /// an idempotent repeat where the entire range is already uniformly at
    /// `new_generation`, or `Err(GenerationMismatch)` on rewind/conflict.
    pub(super) fn admit_range(
        &mut self,
        range: ExtentArenaRange,
        new_generation: ExtentAllocationGeneration,
    ) -> Result<bool, FrameCacheDenial> {
        let admitted = guard_range_from_extent(range);
        let next = guard_generation(new_generation);
        let seen = self.overlapping(admitted);
        let current = active_generation(admitted, &seen);
        if next == current && self.range_uniformly_at(admitted, next) {
            return Ok(false);
        }
        if !can_admit_for_reuse(
            admitted,
            &[],
            ReuseBarrier::CompletedRetirement,
            &seen,
            next,
        ) {
            return Err(FrameCacheDenial::GenerationMismatch {
                current: physical_generation(current),
                requested: new_generation,
            });
        }
        self.insert_carved_and_coalesced(admitted, next);
        Ok(true)
    }

    fn overlapping_seen(&self, range: GuardRange) -> Vec<GuardIdentity> {
        let end = range.offset.saturating_add(range.length);
        let mut found: Vec<GuardIdentity> = self
            .seen
            .range((range.arena, 0)..(range.arena, end))
            .rev()
            .map(|(&(arena, offset), &(length, generation))| GuardIdentity {
                range: GuardRange {
                    arena,
                    offset,
                    length,
                },
                generation,
            })
            .take_while(|entry| ranges_overlap(entry.range, range))
            .collect();
        found.reverse();
        found
    }

    fn overlapping(&self, range: GuardRange) -> Vec<GuardIdentity> {
        let mut found = self.overlapping_seen(range);
        if self.floor.root > 0 || self.floor.seq > 0 {
            found.push(GuardIdentity {
                range,
                generation: self.floor,
            });
        }
        found
    }

    fn range_uniformly_at(&self, range: GuardRange, target: GuardGeneration) -> bool {
        let end = range.offset + range.length;
        if target == self.floor {
            return self
                .overlapping_seen(range)
                .into_iter()
                .all(|entry| entry.generation == target);
        }
        let mut covered_until = range.offset;
        for entry in self.overlapping_seen(range) {
            if entry.generation != target || entry.range.offset > covered_until {
                return false;
            }
            covered_until = covered_until.max(entry.range.offset + entry.range.length);
            if covered_until >= end {
                return true;
            }
        }
        false
    }

    fn insert_carved_and_coalesced(&mut self, admitted: GuardRange, next: GuardGeneration) {
        let end = admitted.offset + admitted.length;
        for older in self.overlapping_seen(admitted) {
            let older_range = older.range;
            self.seen.remove(&(older_range.arena, older_range.offset));
            let older_end = older_range.offset + older_range.length;
            if older_range.offset < admitted.offset {
                self.seen.insert(
                    (older_range.arena, older_range.offset),
                    (admitted.offset - older_range.offset, older.generation),
                );
            }
            if older_end > end {
                self.seen.insert(
                    (older_range.arena, end),
                    (older_end - end, older.generation),
                );
            }
        }

        let mut merged_offset = admitted.offset;
        let mut merged_end = end;
        if let Some((&(_, left_offset), &(left_len, left_gen))) = self
            .seen
            .range((admitted.arena, 0)..(admitted.arena, merged_offset))
            .next_back()
            && left_offset + left_len == merged_offset
            && left_gen == next
        {
            self.seen.remove(&(admitted.arena, left_offset));
            merged_offset = left_offset;
        }
        if let Some(&(right_len, right_gen)) = self.seen.get(&(admitted.arena, merged_end))
            && right_gen == next
        {
            self.seen.remove(&(admitted.arena, merged_end));
            merged_end += right_len;
        }
        self.seen.insert(
            (admitted.arena, merged_offset),
            (merged_end - merged_offset, next),
        );
    }
}
