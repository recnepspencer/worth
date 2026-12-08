use std::sync::{
    atomic::{AtomicIsize, AtomicUsize, Ordering::Relaxed},
    Once,
};

use tracking_allocator::{
    AllocationGroupId, AllocationGroupToken, AllocationRegistry, AllocationTracker, Allocator,
};

#[global_allocator]
static ALLOCATOR: Allocator<std::alloc::System> = Allocator::system();

static INSTALL: Once = Once::new();
static GROUP: AtomicUsize = AtomicUsize::new(0);
static LIVE_BYTES: AtomicIsize = AtomicIsize::new(0);

struct RetainedAllocations;

impl AllocationTracker for RetainedAllocations {
    fn allocated(&self, _: usize, _: usize, wrapped: usize, group: AllocationGroupId) {
        if group.as_usize().get() == GROUP.load(Relaxed) {
            LIVE_BYTES.fetch_add(wrapped as isize, Relaxed);
        }
    }

    fn deallocated(
        &self,
        _: usize,
        _: usize,
        wrapped: usize,
        source: AllocationGroupId,
        _: AllocationGroupId,
    ) {
        if source.as_usize().get() == GROUP.load(Relaxed) {
            LIVE_BYTES.fetch_sub(wrapped as isize, Relaxed);
        }
    }
}

// Group ownership excludes allocations from concurrent courts. Sampling again
// after closing the peers isolates the bytes retained only by the subscriptions.
pub(super) fn during_burst(commit: impl FnOnce()) -> isize {
    INSTALL.call_once(|| {
        AllocationRegistry::set_global_tracker(RetainedAllocations).unwrap();
        AllocationRegistry::enable_tracking();
    });
    let mut group = AllocationGroupToken::register().unwrap();
    GROUP.store(0, Relaxed);
    LIVE_BYTES.store(0, Relaxed);
    GROUP.store(group.id().as_usize().get(), Relaxed);
    let allocation = {
        let _group = group.enter();
        std::hint::black_box(vec![0_u8; 4096])
    };
    assert!(
        LIVE_BYTES.load(Relaxed) >= 4096,
        "allocator tracks the burst group"
    );
    drop(allocation);
    let _group = group.enter();
    commit();
    LIVE_BYTES.load(Relaxed)
}

pub(super) fn retained_bytes() -> isize {
    LIVE_BYTES.load(Relaxed)
}
