//! A global allocator that counts the current thread's allocations and
//! the bytes they requested.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCATIONS: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    static RELEASED: Cell<u64> = const { Cell::new(0) };
}

struct CountingAllocator;

fn release(bytes: usize) {
    let _ = RELEASED.try_with(|count| count.set(count.get() + bytes as u64));
}

fn count(bytes: usize) {
    // `try_with`: an allocation during thread teardown is simply not counted.
    let _ = ALLOCATIONS.try_with(|count| {
        let (allocations, total) = count.get();
        count.set((allocations + 1, total + bytes as u64));
    });
}

#[allow(unsafe_code)]
// SAFETY: every method forwards to `System` with the caller's arguments
// unchanged; counting touches only a thread-local `Cell`, which neither
// allocates nor unwinds.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: forwarded unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: forwarded unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        release(layout.size());
        count(new_size);
        // SAFETY: forwarded unchanged.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        release(layout.size());
        // SAFETY: forwarded unchanged.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: CountingAllocator = CountingAllocator;

/// Requested bytes less released bytes on this thread. Take differences
/// around synchronous work. A release can predate the measurement's first
/// allocation, so the balance is signed.
pub fn byte_balance() -> i128 {
    i128::from(ALLOCATIONS.with(Cell::get).1) - i128::from(RELEASED.with(Cell::get))
}

/// What a piece of work allocated on this thread.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Allocated {
    /// Heap allocations, reallocations included.
    pub count: u64,
    /// Bytes those allocations requested.
    pub bytes: u64,
}

/// Runs `work` and returns its result with what this thread allocated
/// meanwhile.
pub fn allocations_during<T>(work: impl FnOnce() -> T) -> (T, Allocated) {
    let before = ALLOCATIONS.with(Cell::get);
    let result = work();
    let after = ALLOCATIONS.with(Cell::get);
    (
        result,
        Allocated {
            count: after.0 - before.0,
            bytes: after.1 - before.1,
        },
    )
}
