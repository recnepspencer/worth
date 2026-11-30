use std::sync::Arc;

mod block;

use crate::history::data::canonical_record_allocation::{
    RecordAllocationClass, RecordAllocationOrigin,
};
use crate::identity::data::PartitionId;
use crate::transactions::data::outcomes::conflict_class::record_allocation_denial::RecordAllocationDenial;

use super::reservation::{RecordSlotReservation, ReservationOrigin};
#[cfg(test)]
use super::RecordSlotKey;
use super::{PendingRecordReservation, ReclaimedRecordSlot, RecordIdentitySubsystem};

impl RecordIdentitySubsystem {
    /// Release copied/restored pending entries without a live owning handle.
    /// A detached fork calls this on its own copied state; recovery calls it
    /// after replay consumed its canonical reservations. Ordinary origin-sensitive
    /// RAII returns reclaimed slots while append-frontier gaps stay burned.
    pub fn release_unowned_reservations(&self) {
        let reservations = {
            let mut state = self.lock();
            state.replay_gaps.clear();
            state.base_pending_released = true;
            state
                .pending
                .iter()
                .map(|(&(class, partition_id, slot), pending)| {
                    let origin = match pending.origin {
                        RecordAllocationOrigin::AppendFrontier
                        | RecordAllocationOrigin::Carried => ReservationOrigin::AppendFrontier,
                        RecordAllocationOrigin::Reclaimed { .. } => ReservationOrigin::Reclaimed,
                    };
                    RecordSlotReservation::new(
                        Arc::clone(&self.state),
                        class,
                        partition_id,
                        slot,
                        pending.generation,
                        origin,
                    )
                })
                .collect::<Vec<_>>()
        };
        drop(reservations);
    }

    pub fn clear_staged_replay_allocations(&self) -> bool {
        let mut state = self.lock();
        state.replay_slots.clear();
        state.staged_replay_allocations.take().is_some()
    }

    #[cfg(test)]
    pub fn reusable_snapshot(&self) -> Vec<RecordSlotKey> {
        self.lock().reusable.iter().map(|(key, ())| *key).collect()
    }

    #[cfg(test)]
    pub fn frontier_snapshot(&self) -> Vec<(RecordAllocationClass, PartitionId, usize)> {
        self.lock()
            .next_slots
            .iter()
            .map(|(&(class, partition_id), &next_slot)| (class, partition_id, next_slot))
            .collect()
    }

    #[cfg(test)]
    pub fn generation_snapshot(&self) -> Vec<(RecordAllocationClass, PartitionId, u64, u32)> {
        self.lock()
            .generation_high_water
            .iter()
            .map(|(&(class, partition_id, slot), &generation)| {
                (class, partition_id, slot as u64, generation)
            })
            .collect()
    }

    pub(crate) fn pending_snapshot(
        &self,
    ) -> Vec<(
        RecordAllocationClass,
        PartitionId,
        u64,
        u32,
        RecordAllocationOrigin,
    )> {
        self.lock()
            .pending
            .iter()
            .map(|(&(class, partition_id, slot), reservation)| {
                (
                    class,
                    partition_id,
                    slot as u64,
                    reservation.generation,
                    reservation.origin,
                )
            })
            .collect()
    }

    pub fn restore_reusable(
        &self,
        class: RecordAllocationClass,
        partition_id: PartitionId,
        slot: usize,
    ) {
        self.admit_reclaimed(ReclaimedRecordSlot::new(class, partition_id, slot));
    }

    pub fn restore_frontier(
        &self,
        class: RecordAllocationClass,
        partition_id: PartitionId,
        next_slot: usize,
    ) {
        let mut state = self.lock();
        let frontier = state.next_slots.entry((class, partition_id)).or_default();
        *frontier = (*frontier).max(next_slot);
    }

    pub fn restore_generation(
        &self,
        class: RecordAllocationClass,
        partition_id: PartitionId,
        slot: usize,
        generation: u32,
    ) {
        let mut state = self.lock();
        let high_water = state
            .generation_high_water
            .entry((class, partition_id, slot))
            .or_default();
        *high_water = (*high_water).max(generation);
    }

    pub fn restore_pending(
        &self,
        class: RecordAllocationClass,
        partition_id: PartitionId,
        slot: usize,
        generation: u32,
        origin: RecordAllocationOrigin,
    ) -> Result<(), &'static str> {
        let mut state = self.lock();
        let key = (class, partition_id, slot);
        if state.pending.contains_key(&key) {
            return Err("duplicate durable record reservation");
        }
        if state.generation_high_water.get(&key).copied() != Some(generation) {
            return Err("durable record reservation generation is not at high water");
        }
        match origin {
            RecordAllocationOrigin::AppendFrontier => {
                let frontier = state
                    .next_slots
                    .get(&(class, partition_id))
                    .copied()
                    .unwrap_or(0);
                if frontier <= slot {
                    return Err("durable append reservation is beyond its frontier");
                }
            }
            RecordAllocationOrigin::Reclaimed { .. } => {
                if state.reusable.contains_key(&key) {
                    return Err("durable reclaimed reservation is also reusable");
                }
            }
            RecordAllocationOrigin::Carried => {
                return Err("a carried identity is never reserved");
            }
        }
        state
            .pending
            .insert(key, PendingRecordReservation { generation, origin });
        Ok(())
    }

    pub(super) fn reserve_exact(
        &self,
        ordinal: u64,
        class: RecordAllocationClass,
        partition_id: PartitionId,
        slot: usize,
        generation: u32,
        origin: RecordAllocationOrigin,
    ) -> Result<RecordSlotReservation, RecordAllocationDenial> {
        if origin == RecordAllocationOrigin::Carried {
            return Err(RecordAllocationDenial::ReplaySlotUnavailable {
                ordinal,
                class,
                partition_id,
                slot,
            });
        }
        let mut state = self.lock();
        state.fault(class, partition_id).map_err(|cause| {
            RecordAllocationDenial::IdentityPageUnavailable {
                class,
                partition_id,
                cause,
            }
        })?;
        let key = (class, partition_id, slot);
        let restored_origin = match origin {
            RecordAllocationOrigin::AppendFrontier | RecordAllocationOrigin::Carried => {
                ReservationOrigin::AppendFrontier
            }
            RecordAllocationOrigin::Reclaimed { .. } => ReservationOrigin::Reclaimed,
        };
        if state.pending.get(&key).copied() == Some(PendingRecordReservation { generation, origin })
        {
            return Ok(RecordSlotReservation::new(
                Arc::clone(&self.state),
                class,
                partition_id,
                slot,
                generation,
                restored_origin,
            ));
        }
        let prior_generation = match origin {
            RecordAllocationOrigin::AppendFrontier | RecordAllocationOrigin::Carried => 0,
            RecordAllocationOrigin::Reclaimed { prior_generation } => prior_generation,
        };
        let current_generation = state
            .generation_high_water
            .get(&(class, partition_id, slot))
            .copied()
            .unwrap_or(0);
        let expected_generation =
            prior_generation
                .checked_add(1)
                .ok_or(RecordAllocationDenial::GenerationExhausted {
                    class,
                    partition_id,
                    slot,
                })?;
        if current_generation != prior_generation || generation != expected_generation {
            return Err(RecordAllocationDenial::ReplayGenerationMismatch {
                ordinal,
                class,
                partition_id,
                slot,
                expected_generation,
                observed_generation: generation,
            });
        }
        let reservation_origin = match origin {
            RecordAllocationOrigin::Reclaimed { .. } => {
                if !state.reusable.remove(&(class, partition_id, slot)).0 {
                    return Err(RecordAllocationDenial::ReplaySlotUnavailable {
                        ordinal,
                        class,
                        partition_id,
                        slot,
                    });
                }
                ReservationOrigin::Reclaimed
            }
            RecordAllocationOrigin::AppendFrontier | RecordAllocationOrigin::Carried => {
                // Staging admitted this commit's append slots against the
                // frontier and the replay gaps (H0, #389); each live slot is
                // one of them, consumed once, in any order.
                let key = (class, partition_id);
                if !state
                    .replay_slots
                    .get_mut(&key)
                    .is_some_and(|slots| slots.remove(&slot))
                {
                    let expected_slot = state
                        .replay_slots
                        .get(&key)
                        .and_then(|slots| slots.first().copied())
                        .or_else(|| state.next_slots.get(&key).copied())
                        .unwrap_or(0);
                    return Err(RecordAllocationDenial::ReplayAppendFrontierMismatch {
                        ordinal,
                        class,
                        partition_id,
                        expected_slot,
                        observed_slot: slot,
                    });
                }
                ReservationOrigin::AppendFrontier
            }
        };
        state
            .generation_high_water
            .insert((class, partition_id, slot), generation);
        state.pending.insert(
            (class, partition_id, slot),
            PendingRecordReservation { generation, origin },
        );
        super::observation::reserved(&self.state, class, partition_id, slot, generation);
        Ok(RecordSlotReservation::new(
            Arc::clone(&self.state),
            class,
            partition_id,
            slot,
            generation,
            reservation_origin,
        ))
    }
}

impl RecordIdentitySubsystem {
    /// Internal snapshot of live in-memory pending reservations (exposed publicly
    /// only by `worth-relational` under `certification-test-authority`).
    #[doc(hidden)]
    pub fn certification_pending_reservations(&self) -> Vec<(u8, u32, u64, u32, bool)> {
        self.pending_snapshot()
            .into_iter()
            .map(|(class, partition, slot, generation, origin)| {
                let tag = match class {
                    RecordAllocationClass::Entity => 0,
                    RecordAllocationClass::Relation => 1,
                };
                let is_reclaimed = matches!(origin, RecordAllocationOrigin::Reclaimed { .. });
                (tag, partition.0, slot, generation, is_reclaimed)
            })
            .collect()
    }

    /// Internal exact readout of persisted `CHK24` paged pending reservations
    /// (exposed publicly only by `worth-relational` under `certification-test-authority`).
    #[doc(hidden)]
    pub fn certification_persisted_chk24_pending_reservations(
        &self,
    ) -> Result<
        Vec<(u8, u32, u64, u32, bool)>,
        crate::storage::data::RelationalStorageUnavailableCause,
    > {
        let paged = self.lock().paged.clone();
        let Some(base) = paged else {
            return Ok(Vec::new());
        };
        let rows = base.all_rows()?;
        let mut out: Vec<(u8, u32, u64, u32, bool)> = rows
            .pending
            .into_iter()
            .map(|((class, partition, slot), reservation)| {
                let tag = match class {
                    RecordAllocationClass::Entity => 0,
                    RecordAllocationClass::Relation => 1,
                };
                let is_reclaimed =
                    matches!(reservation.origin, RecordAllocationOrigin::Reclaimed { .. });
                (
                    tag,
                    partition.0,
                    slot as u64,
                    reservation.generation,
                    is_reclaimed,
                )
            })
            .collect();
        out.sort_unstable();
        Ok(out)
    }
}

/// Receiver-scoped fixtures for the Relational unit courts.
#[doc(hidden)]
pub trait RecordIdentitySubsystemFixturePort: Sized {
    fn pending_snapshot_for_test(
        &self,
    ) -> Vec<(
        RecordAllocationClass,
        PartitionId,
        u64,
        u32,
        RecordAllocationOrigin,
    )>;
}

impl RecordIdentitySubsystemFixturePort for RecordIdentitySubsystem {
    fn pending_snapshot_for_test(
        &self,
    ) -> Vec<(
        RecordAllocationClass,
        PartitionId,
        u64,
        u32,
        RecordAllocationOrigin,
    )> {
        self.pending_snapshot()
    }
}
