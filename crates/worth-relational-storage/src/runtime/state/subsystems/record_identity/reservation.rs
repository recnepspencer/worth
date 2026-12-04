use super::ThreadSafeArc;
use std::sync::Mutex;

use crate::history::data::record_allocation_class::RecordAllocationClass;
use crate::identity::data::PartitionId;

use super::RecordIdentityState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReservationOrigin {
    AppendFrontier,
    Reclaimed,
}

#[derive(Debug)]
pub(super) struct RecordSlotReservation {
    authority: ThreadSafeArc<Mutex<RecordIdentityState>>,
    class: RecordAllocationClass,
    partition_id: PartitionId,
    pub(super) slot: usize,
    generation: u32,
    pub(super) origin: ReservationOrigin,
    release_on_drop: bool,
}

impl RecordSlotReservation {
    pub(super) fn new(
        authority: ThreadSafeArc<Mutex<RecordIdentityState>>,
        class: RecordAllocationClass,
        partition_id: PartitionId,
        slot: usize,
        generation: u32,
        origin: ReservationOrigin,
    ) -> Self {
        Self {
            authority,
            class,
            partition_id,
            slot,
            generation,
            origin,
            release_on_drop: true,
        }
    }

    pub(super) fn names(
        &self,
        class: RecordAllocationClass,
        partition_id: PartitionId,
        slot: usize,
    ) -> bool {
        self.class == class && self.partition_id == partition_id && self.slot == slot
    }

    pub(super) fn consume(&mut self) {
        self.remove_pending();
        self.release_on_drop = false;
    }

    /// A discarded replay draft leaves its exact reservation for the next attempt.
    pub(super) fn return_to_replay(&mut self) {
        self.release_on_drop = false;
    }

    fn remove_pending(&self) {
        let mut state = self
            .authority
            .lock()
            .expect(/* Proof: The identity mutex protects checked reservations, fallible paged-base faults returning Err before mutation, and container updates with no user callbacks under its guard. */ "record identity lock poisoned");
        let key = (self.class, self.partition_id, self.slot);
        let exact = state
            .pending
            .get(&key)
            .is_some_and(|reservation| reservation.generation == self.generation);
        if exact {
            state.pending.remove(&key);
        }
    }
}

impl Drop for RecordSlotReservation {
    fn drop(&mut self) {
        if !self.release_on_drop {
            return;
        }
        let mut state = self
            .authority
            .lock()
            .expect(/* Proof: The identity mutex protects checked reservations, fallible paged-base faults returning Err before mutation, and container updates with no user callbacks under its guard. */ "record identity lock poisoned");
        let key = (self.class, self.partition_id, self.slot);
        let exact = state
            .pending
            .get(&key)
            .is_some_and(|reservation| reservation.generation == self.generation);
        if exact {
            state.pending.remove(&key);
            if self.origin == ReservationOrigin::Reclaimed {
                state.reusable.insert(key, ());
            }
        }
    }
}
