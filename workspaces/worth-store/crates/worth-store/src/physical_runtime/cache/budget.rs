use std::sync::atomic::{
    AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};

use super::pin_budget::PinBudget;

/// Charges payloads from reservation through eviction, including reusable idle slabs.
#[derive(Debug)]
pub(super) struct CacheBudget {
    pub(super) capacity: usize,
    allocated: AtomicUsize,
    pub(super) pins: PinBudget,
    pub(super) resident: AtomicUsize,
    pub(super) peak_resident: AtomicUsize,
}

impl CacheBudget {
    pub(super) const fn new(capacity: usize, pinned_frames: u32, pin_leases: u32) -> Self {
        Self {
            capacity,
            pins: PinBudget::new(pinned_frames, pin_leases),
            allocated: AtomicUsize::new(0),
            resident: AtomicUsize::new(0),
            peak_resident: AtomicUsize::new(0),
        }
    }

    pub(super) fn has_room(&self, bytes: usize) -> bool {
        bytes <= self.capacity - self.allocated.load(Relaxed)
    }

    pub(super) fn reserve(&self, bytes: usize) -> bool {
        let mut current = self.allocated.load(Relaxed);
        loop {
            if bytes > self.capacity - current {
                return false;
            }
            match self
                .allocated
                .compare_exchange_weak(current, current + bytes, Acquire, Relaxed)
            {
                Ok(_) => return true,
                Err(observed) => current = observed,
            }
        }
    }

    pub(super) fn release(&self, bytes: usize) {
        self.allocated.fetch_sub(bytes, Release);
    }

    pub(super) fn admit_resident(&self, bytes: usize) {
        let resident = self.resident.fetch_add(bytes, Relaxed) + bytes;
        self.peak_resident.fetch_max(resident, Relaxed);
    }
}
