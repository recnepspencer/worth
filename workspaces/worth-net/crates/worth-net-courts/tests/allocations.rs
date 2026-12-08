use std::sync::{
    atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering::Relaxed},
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
static CAPTURE_PEAK: AtomicBool = AtomicBool::new(false);
static CAPTURED_BYTES: AtomicIsize = AtomicIsize::new(0);
static PEAK_BYTES: AtomicIsize = AtomicIsize::new(0);

struct RetainedAllocations;

impl AllocationTracker for RetainedAllocations {
    fn allocated(&self, _: usize, _: usize, wrapped: usize, group: AllocationGroupId) {
        if CAPTURE_PEAK.load(Relaxed) {
            let live = CAPTURED_BYTES.fetch_add(wrapped as isize, Relaxed) + wrapped as isize;
            PEAK_BYTES.fetch_max(live, Relaxed);
        }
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
        if CAPTURE_PEAK.load(Relaxed) {
            CAPTURED_BYTES.fetch_sub(wrapped as isize, Relaxed);
        }
        if source.as_usize().get() == GROUP.load(Relaxed) {
            LIVE_BYTES.fetch_sub(wrapped as isize, Relaxed);
        }
    }
}

// Group ownership excludes allocations from concurrent courts. Sampling again
// after closing the peers isolates the bytes retained only by the subscriptions.
pub(super) fn during_burst(commit: impl FnOnce()) -> isize {
    install();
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

fn install() {
    INSTALL.call_once(|| {
        AllocationRegistry::set_global_tracker(RetainedAllocations).unwrap();
        AllocationRegistry::enable_tracking();
    });
}

/// Run this cost court alone. A transport request allocates on several threads.
pub(crate) struct Peak;

impl Peak {
    pub(crate) fn start() -> Self {
        install();
        assert!(!CAPTURE_PEAK.load(Relaxed));
        CAPTURED_BYTES.store(0, Relaxed);
        PEAK_BYTES.store(0, Relaxed);
        CAPTURE_PEAK.store(true, Relaxed);
        Self
    }

    pub(crate) fn finish(self) -> u64 {
        CAPTURE_PEAK.store(false, Relaxed);
        PEAK_BYTES.load(Relaxed) as u64
    }
}

impl Drop for Peak {
    fn drop(&mut self) {
        CAPTURE_PEAK.store(false, Relaxed);
    }
}
