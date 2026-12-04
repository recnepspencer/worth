use super::{ArenaAllocationDenial, ExtentArenaAllocationOwner};
use worth_store_physical_format::{ExtentArenaId, ExtentArenaRange, PhysicalTierClass};

impl ExtentArenaAllocationOwner {
    /// Reserves a whole batch under the allocator lock. Failed admission
    /// restores the free ranges and issuance frontiers before unlocking.
    pub(in crate::physical_runtime::record_serving) fn reserve_batch(
        &mut self,
        lengths: &[u64],
        anchored_member_budget: bool,
    ) -> Result<Vec<(u64, ExtentArenaRange)>, ArenaAllocationDenial> {
        let initial = self.range_occupancy().0;
        if anchored_member_budget {
            self.require_batch_headroom(initial, lengths.len(), 0)?;
        }
        let first_arena = self.next_arena;
        let first_token = self.next_reservation;
        let mut claims = Vec::with_capacity(lengths.len());
        let result = (|| {
            for &bytes in lengths {
                claims.push(self.reserve_in_tier(bytes, PhysicalTierClass::Primary)?);
            }
            if anchored_member_budget {
                self.require_batch_headroom(
                    initial,
                    lengths.len(),
                    self.free.tails_from(first_arena),
                )?;
            }
            Ok(())
        })();
        if let Err(denial) = result {
            for (token, _) in claims.into_iter().rev() {
                self.cancel(token)
                    .expect("the batch exclusively holds its unexposed claims");
            }
            for raw in first_arena..self.next_arena {
                let arena = ExtentArenaId::new(raw).expect("allocator frontier is nonzero");
                let range = ExtentArenaRange::new(arena, 0, self.capacity.get())
                    .expect("an empty newly allocated arena has its entire capacity");
                self.free
                    .take_exact(range)
                    .expect("cancelling the batch restores each fresh arena");
            }
            self.next_arena = first_arena;
            self.next_reservation = first_token;
            return Err(denial);
        }
        Ok(claims)
    }

    fn require_batch_headroom(
        &self,
        occupied: usize,
        extents: usize,
        fresh_tails: usize,
    ) -> Result<(), ArenaAllocationDenial> {
        let required = occupied
            .checked_add(extents)
            .and_then(|entries| entries.checked_add(fresh_tails))
            .ok_or(ArenaAllocationDenial::Capacity)?;
        self.require_range_capacity(required)
    }
}

#[cfg(test)]
mod tests;
