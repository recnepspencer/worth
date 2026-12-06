//! Process-wide requested heap accounting for a fresh profiler process.
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use tracking_allocator::{AllocationGroupId, AllocationRegistry, AllocationTracker};

#[global_allocator]
static ALLOCATOR: tracking_allocator::Allocator<std::alloc::System> =
    tracking_allocator::Allocator::system();
static LIVE: AtomicIsize = AtomicIsize::new(0);
static PEAK: AtomicIsize = AtomicIsize::new(0);

pub(super) fn start() {
    AllocationRegistry::set_global_tracker(Footprint).unwrap();
    AllocationRegistry::enable_tracking();
}

struct Footprint;

impl AllocationTracker for Footprint {
    fn allocated(&self, _: usize, bytes: usize, _: usize, _: AllocationGroupId) {
        let live = LIVE.fetch_add(bytes as isize, Relaxed) + bytes as isize;
        PEAK.fetch_max(live, Relaxed);
    }

    fn deallocated(
        &self,
        _: usize,
        bytes: usize,
        _: usize,
        _: AllocationGroupId,
        _: AllocationGroupId,
    ) {
        LIVE.fetch_sub(bytes as isize, Relaxed);
    }
}

pub(super) fn sample() -> (isize, isize) {
    (LIVE.load(Relaxed), PEAK.load(Relaxed))
}

pub(super) fn start_stage() {
    PEAK.store(LIVE.load(Relaxed), Relaxed);
}
