//! The commit cost probe shared by phase courts and the opt-in `--release`
//! SQLite parity probe (`worth-query-testkit-host`'s
//! `worth_sqlite_parity_probe` binary). This court binary installs
//! `tracking_allocator` as its global allocator, so an allocation window
//! counts exactly the heap allocations of its own thread; the build-profile
//! guard refuses debug-profile benchmark numbers unless explicitly allowed.
pub(crate) use worth_query_testkit_host::facade::host::commit_cost::MediaCost;
use worth_query_testkit_host::facade::host::commit_cost::{
    admit_profile, allocation_probe_is_installed, measure_allocations, AllocDelta, BuildProfile,
    RefusedDebugProfile,
};

#[test]
fn allocation_window_counts_exact_heap_allocations_on_its_thread() {
    let (buffer, allocated) =
        measure_allocations(|| std::hint::black_box(Vec::<u8>::with_capacity(4096)));
    assert_eq!(
        allocated,
        AllocDelta {
            alloc_count: 1,
            alloc_bytes: 4096,
        }
    );
    assert_eq!(buffer.capacity(), 4096);
    assert!(allocation_probe_is_installed());
    let (sum, free) = measure_allocations(|| std::hint::black_box(2_u64) + 2);
    assert_eq!(sum, 4);
    assert_eq!(
        free,
        AllocDelta::default(),
        "allocation-free work counts nothing"
    );
    let other_thread = std::thread::spawn(|| Vec::<u8>::with_capacity(64));
    let (_, joined) = measure_allocations(|| other_thread.join().unwrap().capacity());
    assert_eq!(
        joined.alloc_bytes, 0,
        "another thread's allocation never enters this window"
    );
}

#[test]
fn debug_profile_benchmark_is_refused_unless_explicitly_allowed() {
    assert_eq!(admit_profile(false, false), Ok(BuildProfile::Release));
    assert_eq!(admit_profile(false, true), Ok(BuildProfile::Release));
    assert_eq!(admit_profile(true, true), Ok(BuildProfile::DebugAllowed));
    assert_eq!(admit_profile(true, false), Err(RefusedDebugProfile));
    assert!(RefusedDebugProfile
        .to_string()
        .starts_with("RefusedDebugProfile"));
}
