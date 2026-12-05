//! Thread-attributed allocation counts over the court binary's tracking
//! allocator. Only allocations the calling thread makes while its group is
//! open are counted, so parallel courts add no noise.
use std::cell::Cell;
use std::sync::Once;
use tracking_allocator::{
    AllocationGroupId, AllocationGroupToken, AllocationRegistry, AllocationTracker,
};

static INSTALL: Once = Once::new();
thread_local! {
    static GROUP: Cell<usize> = const { Cell::new(0) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
}

struct Counter;

impl AllocationTracker for Counter {
    fn allocated(&self, _: usize, size: usize, _: usize, group: AllocationGroupId) {
        if GROUP.with(Cell::get) == group.as_usize().get() {
            ALLOCATIONS.with(|count| count.set(count.get() + 1));
            BYTES.with(|bytes| bytes.set(bytes.get() + size));
        }
    }

    fn deallocated(
        &self,
        _: usize,
        _: usize,
        _: usize,
        _: AllocationGroupId,
        _: AllocationGroupId,
    ) {
    }
}

/// Heap allocations and requested bytes one measured window made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Allocations {
    pub(super) count: usize,
    pub(super) bytes: usize,
}

/// Counts what `operation` allocates on this thread.
pub(super) fn count<T>(operation: impl FnOnce() -> T) -> (T, Allocations) {
    INSTALL.call_once(|| {
        AllocationRegistry::set_global_tracker(Counter).expect("one court-binary tracker");
        AllocationRegistry::enable_tracking();
    });
    let mut token = AllocationGroupToken::register().expect("one allocation group");
    let identity = token.id().as_usize().get();
    let guard = token.enter();
    GROUP.with(|group| assert_eq!(group.replace(identity), 0, "one open window"));
    ALLOCATIONS.with(|count| count.set(0));
    BYTES.with(|bytes| bytes.set(0));
    struct Close;
    impl Drop for Close {
        fn drop(&mut self) {
            GROUP.with(|group| group.set(0));
        }
    }
    let close = Close;
    let value = operation();
    let counted = Allocations {
        count: ALLOCATIONS.with(Cell::get),
        bytes: BYTES.with(Cell::get),
    };
    drop(close);
    drop(guard);
    (value, counted)
}

/// Calls each measured window makes after its warm-up.
pub(super) const CALLS: usize = 64;

/// Allocations of [`CALLS`] calls of `call`, after a warm-up that fills the
/// thread's reusable cells.
pub(super) fn over_calls(mut call: impl FnMut()) -> Allocations {
    for _ in 0..8 {
        call();
    }
    let ((), total) = count(|| {
        for _ in 0..CALLS {
            call();
        }
    });
    total
}
