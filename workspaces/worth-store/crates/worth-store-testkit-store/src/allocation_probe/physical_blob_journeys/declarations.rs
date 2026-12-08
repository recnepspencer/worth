pub use {std::alloc::System, std::sync::atomic::AtomicUsize, std::sync::atomic::Ordering};

pub use {
    tracking_allocator::AllocationGroupId, tracking_allocator::AllocationGroupToken,
    tracking_allocator::AllocationRegistry, tracking_allocator::AllocationTracker,
    tracking_allocator::Allocator,
};

pub static ALLOCATOR: Allocator<System> = tracking_allocator::Allocator::system();

pub static LIVE: AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub static PEAK: AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static LARGE_LIVE: AtomicUsize = AtomicUsize::new(0);
static LARGE_PEAK: AtomicUsize = AtomicUsize::new(0);
/// The one scoped group (0 before any is registered) and its live bytes.
pub static SCOPED_GROUP: AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub static SCOPED_LIVE: AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct ProcessHeapTracker {
    large_allocation_bytes: usize,
}

pub fn scoped(group: &AllocationGroupId) -> bool {
    group.as_usize().get() == SCOPED_GROUP.load(std::sync::atomic::Ordering::Acquire)
}

impl AllocationTracker for ProcessHeapTracker {
    fn allocated(
        &self,
        _address: usize,
        object_size: usize,
        wrapped_size: usize,
        group: AllocationGroupId,
    ) {
        let live = LIVE.fetch_add(wrapped_size, std::sync::atomic::Ordering::AcqRel) + wrapped_size;
        PEAK.fetch_max(live, std::sync::atomic::Ordering::AcqRel);
        if object_size >= self.large_allocation_bytes {
            let large_live = LARGE_LIVE.fetch_add(wrapped_size, Ordering::AcqRel) + wrapped_size;
            LARGE_PEAK.fetch_max(large_live, Ordering::AcqRel);
        }
        if scoped(&group) {
            SCOPED_LIVE.fetch_add(wrapped_size, std::sync::atomic::Ordering::AcqRel);
        }
    }

    fn deallocated(
        &self,
        _address: usize,
        object_size: usize,
        wrapped_size: usize,
        source_group: AllocationGroupId,
        _current_group: AllocationGroupId,
    ) {
        LIVE.fetch_sub(wrapped_size, std::sync::atomic::Ordering::AcqRel);
        if object_size >= self.large_allocation_bytes {
            LARGE_LIVE.fetch_sub(wrapped_size, Ordering::AcqRel);
        }
        if scoped(&source_group) {
            SCOPED_LIVE.fetch_sub(wrapped_size, std::sync::atomic::Ordering::AcqRel);
        }
    }
}

/// Allocation-event high-water of all threads in this isolated child process.
/// Tracking begins after Store bootstrap and captures even short-lived buffers.
/// Each child invokes this once, so no earlier tracked allocations are omitted.
pub fn peak_live_bytes_during<T>(operation: impl FnOnce() -> T) -> (T, usize) {
    let (result, peak, _) = peak_live_bytes_by_allocation_size(usize::MAX, operation);
    (result, peak)
}

/// Returns the whole-process peak and the peak attributable to allocations
/// whose requested size meets the supplied minimum.
pub fn peak_live_bytes_by_allocation_size<T>(
    large_allocation_bytes: usize,
    operation: impl FnOnce() -> T,
) -> (T, usize, usize) {
    tracking_allocator::AllocationRegistry::set_global_tracker(ProcessHeapTracker {
        large_allocation_bytes,
    })
    .expect("one allocator probe per C11 child process");
    tracking_allocator::AllocationRegistry::enable_tracking();
    let result = operation();
    tracking_allocator::AllocationRegistry::disable_tracking();
    (
        result,
        PEAK.load(Ordering::Acquire),
        LARGE_PEAK.load(Ordering::Acquire),
    )
}

/// Runs `operation` with its calling thread's allocations attributed to the
/// child's one scoped group. Other threads' allocations are never counted;
/// scoped bytes freed anywhere are. Call inside `peak_live_bytes_during`.
pub fn attribute_allocations<T>(operation: impl FnOnce() -> T) -> T {
    let mut token =
        tracking_allocator::AllocationGroupToken::register().expect("one scoped allocation group");
    let previous = SCOPED_GROUP.swap(
        token.id().as_usize().get(),
        std::sync::atomic::Ordering::AcqRel,
    );
    assert_eq!(
        previous, 0,
        "one scoped allocation group per C11 child process"
    );
    let guard = token.enter();
    let result = operation();
    // Dropping the guard exits once; this crate's `exit()` would pop twice.
    drop(guard);
    result
}

/// Bytes the scoped operation allocated that are still live now.
pub fn attributed_live_bytes() -> usize {
    SCOPED_LIVE.load(std::sync::atomic::Ordering::Acquire)
}
