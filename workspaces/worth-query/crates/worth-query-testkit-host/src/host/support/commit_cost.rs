//! Commit cost measurement shared by the `commit_cost_probe` courts and the
//! opt-in `--release` SQLite parity probe binary. A measuring binary installs
//! `tracking_allocator::Allocator::system()` as its `#[global_allocator]`;
//! every heap allocation on the measuring thread is then attributed to the
//! open window exactly, with no production counter and no way for measured
//! code to opt out. Without that allocator a window counts nothing, so each
//! measuring binary proves its installation (`allocation_probe_is_installed`)
//! before trusting a count. Media cost is the difference of two snapshots of
//! the Home's own Store media observer. The build-profile guard refuses
//! debug-profile benchmark numbers unless the caller explicitly allows them.
use std::cell::Cell;
use std::sync::Once;
use tracking_allocator::{AllocationGroupId, AllocationRegistry, AllocationTracker};
use worth_query_host::facade::storage::MediaCounterSnapshot;

/// Heap allocations one measured window performed on its own thread. A
/// reallocation is one allocation of the new size (the allocator does not
/// override `realloc`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AllocDelta {
    pub alloc_count: u64,
    pub alloc_bytes: u64,
}

thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static ALLOC_COUNT: Cell<u64> = const { Cell::new(0) };
    static ALLOC_BYTES: Cell<u64> = const { Cell::new(0) };
    static LARGEST_ALLOCATION: Cell<usize> = const { Cell::new(0) };
}

struct WindowTracker;
impl AllocationTracker for WindowTracker {
    fn allocated(&self, _: usize, object_size: usize, _: usize, _: AllocationGroupId) {
        super::stack_placement::observe_allocation();
        if ACTIVE.with(Cell::get) {
            ALLOC_COUNT.with(|count| count.set(count.get() + 1));
            ALLOC_BYTES.with(|bytes| bytes.set(bytes.get() + object_size as u64));
            LARGEST_ALLOCATION.with(|largest| largest.set(largest.get().max(object_size)));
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

static INSTALL_TRACKER: Once = Once::new();

/// Clears the thread's window even when the measured operation panics.
struct WindowReset;
impl Drop for WindowReset {
    fn drop(&mut self) {
        ACTIVE.with(|active| active.set(false));
    }
}

/// Installs this process's one allocation tracker, which also feeds
/// `stack_placement` windows.
pub(super) fn install_allocation_tracker() {
    INSTALL_TRACKER.call_once(|| {
        AllocationRegistry::set_global_tracker(WindowTracker)
            .expect("the process installs one allocation tracker");
        AllocationRegistry::enable_tracking();
    });
}

/// Runs `operation` inside one allocation window on the calling thread.
pub fn measure_allocations<T>(operation: impl FnOnce() -> T) -> (T, AllocDelta) {
    install_allocation_tracker();
    ACTIVE.with(|active| {
        assert!(!active.get(), "windows do not nest");
        active.set(true);
    });
    let reset = WindowReset;
    ALLOC_COUNT.with(|count| count.set(0));
    ALLOC_BYTES.with(|bytes| bytes.set(0));
    LARGEST_ALLOCATION.with(|largest| largest.set(0));
    let value = operation();
    let delta = AllocDelta {
        alloc_count: ALLOC_COUNT.with(Cell::get),
        alloc_bytes: ALLOC_BYTES.with(Cell::get),
    };
    drop(reset);
    (value, delta)
}

/// Measures the largest allocation on the calling thread during a window.
pub fn measure_largest_allocation<T>(operation: impl FnOnce() -> T) -> (T, usize) {
    let (value, _) = measure_allocations(operation);
    (value, LARGEST_ALLOCATION.with(Cell::get))
}

/// Whether this binary's global allocator reports into allocation windows:
/// one `Vec::with_capacity(4096)` must count as exactly one 4096-byte allocation.
pub fn allocation_probe_is_installed() -> bool {
    let (_, delta) = measure_allocations(|| std::hint::black_box(Vec::<u8>::with_capacity(4096)));
    delta
        == AllocDelta {
            alloc_count: 1,
            alloc_bytes: 4096,
        }
}

/// Store media one window performed, counted by the Home's media observer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaCost {
    pub files_created: u64,
    pub full_syncs: u64,
    pub barrier_syncs: u64,
    pub directory_syncs: u64,
    pub replacements: u64,
    pub writes: u64,
}

impl MediaCost {
    pub fn between(before: MediaCounterSnapshot, after: MediaCounterSnapshot) -> Self {
        let writes = |snapshot: MediaCounterSnapshot| {
            snapshot.positioned_write_attempts() + snapshot.append_attempts()
        };
        Self {
            files_created: after.created_files() - before.created_files(),
            full_syncs: after.full_syncs() - before.full_syncs(),
            barrier_syncs: after.barrier_syncs() - before.barrier_syncs(),
            directory_syncs: after.directory_syncs() - before.directory_syncs(),
            replacements: after.replacements() - before.replacements(),
            writes: writes(after) - writes(before),
        }
    }
}

impl std::ops::AddAssign for MediaCost {
    fn add_assign(&mut self, other: Self) {
        self.files_created += other.files_created;
        self.full_syncs += other.full_syncs;
        self.barrier_syncs += other.barrier_syncs;
        self.directory_syncs += other.directory_syncs;
        self.replacements += other.replacements;
        self.writes += other.writes;
    }
}

/// The build profile a benchmark run was admitted under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildProfile {
    Release,
    DebugAllowed,
}

/// A debug-profile benchmark run without `--allow-debug`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefusedDebugProfile;

impl std::fmt::Display for RefusedDebugProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "RefusedDebugProfile: benchmark numbers require a --release build \
             (debug assertions are enabled); pass --allow-debug to run anyway",
        )
    }
}

/// Admits a benchmark run: release always, debug only when explicitly allowed.
pub fn admit_profile(
    debug_assertions: bool,
    allow_debug: bool,
) -> Result<BuildProfile, RefusedDebugProfile> {
    match (debug_assertions, allow_debug) {
        (false, _) => Ok(BuildProfile::Release),
        (true, true) => Ok(BuildProfile::DebugAllowed),
        (true, false) => Err(RefusedDebugProfile),
    }
}
