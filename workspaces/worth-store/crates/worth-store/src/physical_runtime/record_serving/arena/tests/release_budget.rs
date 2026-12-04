use super::*;

#[test]
fn full_published_index_reconstructs_under_the_same_budget() {
    let mut live =
        ExtentArenaAllocationOwner::new(ExtentArenaCapacity::DEFAULT, 4096, 5, 2).unwrap();
    let mut reopened =
        ExtentArenaAllocationOwner::new(ExtentArenaCapacity::DEFAULT, 4096, 5, 2).unwrap();
    for offset in [0, 8192, 16384, 24576, 32768] {
        let free = range(1, offset, 4096);
        live.admit_durable_release(free).unwrap();
        reopened.restore_free_range(free).unwrap();
    }
    for owner in [&mut live, &mut reopened] {
        owner.admit_durable_release(range(1, 4096, 4096)).unwrap();
        owner.admit_durable_release(range(1, 12288, 4096)).unwrap();
        assert_eq!(owner.reserve(20480).unwrap().1, range(1, 0, 20480));
    }
}

#[test]
fn recovered_claim_splits_exact_free_range() {
    let mut owner =
        ExtentArenaAllocationOwner::new(ExtentArenaCapacity::DEFAULT, 4096, 8, 2).unwrap();
    owner.restore_free_range(range(1, 0, 20480)).unwrap();
    let claim = owner.restore_claim(range(1, 4096, 8192)).unwrap();
    assert_eq!(owner.reserve(4096).unwrap().1, range(1, 0, 4096));
    assert_eq!(owner.reserve(8192).unwrap().1, range(1, 12288, 8192));
    assert_eq!(
        owner.restore_claim(range(1, 4096, 8192)),
        Err(ArenaAllocationDenial::Overlap)
    );
    owner.cancel(claim).unwrap();
    assert_eq!(owner.reserve(8192).unwrap().1, range(1, 4096, 8192));
}

#[test]
fn recovered_unpublished_arena_claim_checks_budget_before_mutation() {
    let mut owner =
        ExtentArenaAllocationOwner::new(ExtentArenaCapacity::DEFAULT, 4096, 6, 1).unwrap();
    assert_eq!(
        owner.restore_claim(range(9, 4096, 4096)),
        Err(ArenaAllocationDenial::RangeBudget {
            required: 11,
            maximum: 6,
        })
    );
    let claim = owner.restore_claim(range(2, 4096, 4096)).unwrap();
    assert_eq!(owner.reserve(4096).unwrap().1, range(2, 0, 4096));
    owner.cancel(claim).unwrap();
}

#[test]
fn full_index_admits_coalescing_release_but_not_a_new_isolated_range() {
    let mut allocator =
        ExtentArenaAllocationOwner::new(ExtentArenaCapacity::DEFAULT, 4096, 5, 2).unwrap();
    for offset in [0, 8192, 16384, 24576] {
        allocator
            .restore_free_range(range(1, offset, 4096))
            .unwrap();
    }
    let bridge = range(1, 4096, 4096);
    allocator.preflight_release(bridge).unwrap();
    allocator.admit_durable_release(bridge).unwrap();
    assert_eq!(allocator.reserve(12288).unwrap().1, range(1, 0, 12288));
    allocator
        .admit_durable_release(range(1, 32768, 4096))
        .unwrap();
    allocator
        .admit_durable_release(range(1, 40960, 4096))
        .unwrap();
    let isolated = range(1, 49152, 4096);
    assert_eq!(
        allocator.preflight_release(isolated),
        Err(ArenaAllocationDenial::RangeBudget {
            required: 6,
            maximum: 5,
        })
    );
    assert_eq!(
        allocator.admit_durable_release(isolated),
        Err(ArenaAllocationDenial::RangeBudget {
            required: 6,
            maximum: 5,
        })
    );
    // Pressure did not mutate either index; an adjacent bridge still succeeds.
    allocator
        .admit_durable_release(range(1, 20480, 4096))
        .unwrap();
}

/// `headroomVectors` of `specs/lean/sustained_commit_retention`: (free
/// ranges, ranges after the release, in-flight reservations, budget, retires).
/// The release is isolated (one more range), extends the last hole (same
/// count) or bridges the first two holes (one fewer).
#[test]
fn release_headroom_reproduces_the_lean_model_vectors() {
    assert_eq!(arena_range_budget(64 * 1024), 15);
    assert_eq!(arena_range_budget(1 << 20), 255);
    assert_eq!(batch_range_share(15), 7);
    assert_eq!(batch_range_share(255), 127);
    let vectors: [(u64, u64, usize, usize, bool); 8] = [
        (8, 9, 0, 15, false),
        (7, 8, 0, 15, true),
        (8, 8, 0, 15, true),
        (8, 7, 0, 15, true),
        (127, 128, 0, 255, true),
        (128, 129, 0, 255, false),
        (100, 101, 28, 255, false),
        (100, 101, 27, 255, true),
    ];
    for (holes, after, reservations, budget, retires) in vectors {
        let mut owner =
            ExtentArenaAllocationOwner::new(ExtentArenaCapacity::DEFAULT, 4096, budget, 2).unwrap();
        // Each 4 KiB reservation consumes one 4 KiB hole exactly, leaving
        // `holes` free ranges beside `reservations` in-flight claims.
        let restored = holes + reservations as u64;
        for hole in 0..restored {
            owner
                .restore_free_range(range(1, hole * 8192, 4096))
                .unwrap();
        }
        for _ in 0..reservations {
            owner.reserve(4096).unwrap();
        }
        let release = match after.cmp(&holes) {
            std::cmp::Ordering::Greater => range(1, restored * 8192 + 4096 * 3, 4096),
            std::cmp::Ordering::Equal => range(1, (restored - 1) * 8192 + 4096, 4096),
            std::cmp::Ordering::Less => range(1, 4096, 4096),
        };
        assert_eq!(
            owner.release_keeps_allocation_headroom(release),
            retires,
            "{holes} holes, {after} after, {reservations} reservations, budget {budget}"
        );
    }
}

#[test]
fn fragmentation_starts_before_release_deferral_as_modeled() {
    let mut owner =
        ExtentArenaAllocationOwner::new(ExtentArenaCapacity::DEFAULT, 4096, 16, 3).unwrap();
    for offset in [0, 8192, 16384] {
        owner.restore_free_range(range(1, offset, 4096)).unwrap();
    }
    assert!(owner.fragmented_candidates(3).is_empty());
    owner.restore_free_range(range(1, 24576, 4096)).unwrap();
    assert_eq!(
        owner.fragmented_candidates(3),
        vec![ExtentArenaId::new(1).unwrap()]
    );
    assert!(owner.release_keeps_allocation_headroom(range(1, 32768, 4096)));
    for offset in [32768, 40960, 49152, 57344] {
        owner.restore_free_range(range(1, offset, 4096)).unwrap();
    }
    assert!(!owner.release_keeps_allocation_headroom(range(1, 65536, 4096)));
}
