//! Physical execution stacks for heavy public owner operations.
//!
//! An operation starts on the caller's stack when that stack still holds the
//! red zone, and otherwise on a fresh segment of the same thread. The red zone
//! must cover the stack one operation uses before it reaches the next entry,
//! which checks again. Unoptimized frames need far more of it than optimized
//! ones, so the red zone follows `debug_assertions`, which is profile-wide in
//! every WORTH workspace, rather than this crate's own opt-level.

// Unoptimized peaks measured 3.08 MiB.
#[cfg(all(not(target_arch = "wasm32"), debug_assertions))]
pub(crate) const EXECUTION_STACK_RED_ZONE_BYTES: usize = 4 * 1024 * 1024;
// Optimized operations measured under 1 MiB between entries. A 2 MiB thread
// runs them in place; a 1 MiB main thread still grows.
#[cfg(all(not(target_arch = "wasm32"), not(debug_assertions)))]
pub(crate) const EXECUTION_STACK_RED_ZONE_BYTES: usize = 1536 * 1024;
#[cfg(not(target_arch = "wasm32"))]
const EXECUTION_STACK_SEGMENT_BYTES: usize = 8 * 1024 * 1024;

/// Execute on this thread, growing its stack when measured work needs room.
/// Borrowed and non-Send callbacks and results retain their original bounds.
#[inline(never)]
pub fn run_with_execution_stack<Output>(operation: impl FnOnce() -> Output) -> Output {
    #[cfg(target_arch = "wasm32")]
    {
        operation()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        stacker::maybe_grow(
            EXECUTION_STACK_RED_ZONE_BYTES,
            EXECUTION_STACK_SEGMENT_BYTES,
            move || invoke(operation),
        )
    }
}

// Keep a heavy callback's frame after the stack decision in optimized builds.
#[cfg(not(target_arch = "wasm32"))]
#[inline(never)]
fn invoke<Output>(operation: impl FnOnce() -> Output) -> Output {
    operation()
}
