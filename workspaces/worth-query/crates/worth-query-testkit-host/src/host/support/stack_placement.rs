//! Where on the stack a measured operation's heap allocations ran. The
//! allocation tracker records the address of a local at every allocation of an
//! open window. A caller compares that span with its own stack: work that
//! stayed on the caller's stack lies between the caller's frame and its stack
//! limit, while work moved to a fresh segment lies outside that range. This
//! needs no production counter and observes any public entry.
use std::cell::Cell;

thread_local! {
    static SAMPLING: Cell<bool> = const { Cell::new(false) };
    static LOWEST: Cell<usize> = const { Cell::new(usize::MAX) };
    static HIGHEST: Cell<usize> = const { Cell::new(0) };
    static SAMPLES: Cell<u64> = const { Cell::new(0) };
}

/// Stack addresses one window's allocations ran at, on the measuring thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocationStackSpan {
    pub lowest: usize,
    pub highest: usize,
    /// Allocations sampled; an empty span proves nothing.
    pub sampled_allocations: u64,
}

impl AllocationStackSpan {
    /// Whether every sample lies within `remaining` bytes below `frame`, the
    /// caller's own stack as seen from the frame that opened the window.
    pub fn within_caller_stack(&self, frame: usize, remaining: usize) -> bool {
        self.sampled_allocations > 0 && self.highest <= frame && frame - self.lowest <= remaining
    }
}

/// The address of a local in the calling frame.
#[inline(never)]
pub fn stack_address() -> usize {
    let marker = 0_u8;
    std::hint::black_box(std::ptr::addr_of!(marker)) as usize
}

/// Called by the window tracker for each allocation on this thread.
pub(super) fn observe_allocation() {
    if SAMPLING.with(Cell::get) {
        let address = stack_address();
        LOWEST.with(|lowest| lowest.set(lowest.get().min(address)));
        HIGHEST.with(|highest| highest.set(highest.get().max(address)));
        SAMPLES.with(|count| count.set(count.get() + 1));
    }
}

struct SamplingReset;
impl Drop for SamplingReset {
    fn drop(&mut self) {
        SAMPLING.with(|sampling| sampling.set(false));
    }
}

/// Runs `operation` and reports the stack span of its allocations.
pub fn measure_allocation_stack_span<T>(operation: impl FnOnce() -> T) -> (T, AllocationStackSpan) {
    super::commit_cost::install_allocation_tracker();
    LOWEST.with(|lowest| lowest.set(usize::MAX));
    HIGHEST.with(|highest| highest.set(0));
    SAMPLES.with(|count| count.set(0));
    SAMPLING.with(|sampling| {
        assert!(!sampling.get(), "stack windows do not nest");
        sampling.set(true);
    });
    let reset = SamplingReset;
    let value = operation();
    drop(reset);
    let span = AllocationStackSpan {
        lowest: LOWEST.with(Cell::get),
        highest: HIGHEST.with(Cell::get),
        sampled_allocations: SAMPLES.with(Cell::get),
    };
    (value, span)
}
