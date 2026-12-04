//! Candidate admission reads the eviction order's totals instead of walking
//! the frame table: the totals follow every link and unlink exactly as
//! `specs/lean/eviction_replacement_window` decides.
use super::*;

fn key(identity: StableStoreIdentity, block: u64, length: u32) -> PhysicalFrameKey {
    PhysicalFrameKey::new(identity, coordinate(block, length))
}

fn window(pool: &PhysicalResidencyPool) -> (u64, usize) {
    let (order, recount) = pool.inner.replacement_window();
    assert_eq!(
        order, recount,
        "the order's totals drifted from the recount"
    );
    order
}

/// `vector_replay_totals`, `vector_replay_order` and
/// `vector_replay_matches_scan` in `EvictionReplacementWindow.lean`.
#[test]
fn replacement_window_reproduces_the_lean_model_vectors() {
    let identity = store(41);
    let pool = PhysicalResidencyPool::open(identity, limits(96, 3, 1, 96, 4)).unwrap();
    let read = allocation(&pool, READ_SCOPE);
    let (a, b, c, d) = (
        key(identity, 1, 32),
        key(identity, 2, 16),
        key(identity, 3, 24),
        key(identity, 4, 32),
    );
    let mut trace = Vec::new();
    drop(
        expect_fault(&pool, &read, a)
            .load(|bytes| fill(bytes, 1))
            .unwrap(),
    );
    trace.push(window(&pool));
    drop(
        expect_fault(&pool, &read, b)
            .load(|bytes| fill(bytes, 2))
            .unwrap(),
    );
    trace.push(window(&pool));
    let pinned_a = expect_hit(&pool, &read, a);
    trace.push(window(&pool));
    drop(
        expect_fault(&pool, &read, c)
            .load(|bytes| fill(bytes, 3))
            .unwrap(),
    );
    trace.push(window(&pool));
    drop(pinned_a);
    trace.push(window(&pool));
    let pinned_b = expect_hit(&pool, &read, b);
    trace.push(window(&pool));
    // A second pin of a pinned frame unlinks nothing.
    let repinned_b = expect_hit(&pool, &read, b);
    trace.push(window(&pool));
    drop(pinned_b);
    assert_eq!(
        window(&pool),
        (56, 2),
        "a frame still pinned stays unlinked"
    );
    drop(repinned_b);
    trace.push(window(&pool));
    // 72 resident bytes and a 32-byte fault exceed 96: the oldest linked
    // frame (3) is evicted before 4 loads.
    let evictions = pool.counters().evictions();
    let fault = expect_fault(&pool, &read, d);
    assert_eq!(pool.counters().evictions(), evictions + 1);
    trace.push(window(&pool));
    drop(fault.load(|bytes| fill(bytes, 4)).unwrap());
    trace.push(window(&pool));
    assert_eq!(
        trace,
        [
            (32, 1),
            (48, 2),
            (16, 1),
            (40, 2),
            (72, 3),
            (56, 2),
            (56, 2),
            (72, 3),
            (48, 2),
            (80, 3),
        ]
    );
    assert!(matches!(
        pool.access_frame(&read, c),
        Ok(PhysicalFrameAccess::Fault(_))
    ));
}

/// The window admits a candidate the resident frames could make room for,
/// and refuses one only pinned frames would have to yield to.
#[test]
fn candidate_admission_charges_only_frames_the_order_cannot_evict() {
    let identity = store(42);
    let pool =
        PhysicalResidencyPool::open(identity, limits(64, 2, 2, candidate_batch_bytes(1) + 64, 3))
            .unwrap();
    let read = allocation(&pool, READ_SCOPE);
    let (first, second) = (key(identity, 1, 32), key(identity, 2, 32));
    drop(
        expect_fault(&pool, &read, first)
            .load(|bytes| fill(bytes, 1))
            .unwrap(),
    );
    let pinned = expect_fault(&pool, &read, second)
        .load(|bytes| fill(bytes, 2))
        .unwrap();
    assert_eq!(window(&pool), (32, 1));
    let candidate = [PhysicalCandidateFrameKey::fragment(key(identity, 3, 32))];
    let write = candidate_allocation(&pool, 1);
    // 32 fixed bytes (the pinned frame) plus 32 fit 64: the linked frame yields.
    let batch = pool.reserve_candidate_frames(&write, &candidate).unwrap();
    drop(batch);
    drop(write);
    let pinned_first = expect_hit(&pool, &read, first);
    assert_eq!(window(&pool), (0, 0));
    let write = candidate_allocation(&pool, 1);
    // Both resident frames pinned: 64 fixed bytes leave no room for 32.
    assert!(matches!(
        pool.reserve_candidate_frames(&write, &candidate),
        Err(PhysicalResidencyDenial::Pressure(_))
    ));
    drop((pinned, pinned_first));
    assert_eq!(window(&pool), (64, 2));
}

/// Pinning a dirty frame its lease left unpinned unlinks nothing: it was
/// never linked, and the window keeps only the clean frame.
#[test]
fn pinning_an_unlinked_dirty_frame_leaves_the_window_unchanged() {
    let identity = store(43);
    let pool = PhysicalResidencyPool::open(identity, limits(128, 3, 2, 64, 3)).unwrap();
    let write = pool
        .begin_foreground_write_operation(nonzero_bytes(8))
        .unwrap();
    let (dirty_key, clean_key) = (key(identity, 1, 8), key(identity, 2, 16));
    let source = expect_fault(&pool, &write, dirty_key)
        .load(|bytes| fill(bytes, 1))
        .unwrap();
    drop(
        expect_fault(&pool, &write, clean_key)
            .load(|bytes| fill(bytes, 2))
            .unwrap(),
    );
    let dirty = source
        .begin_dirty_replacement(&write)
        .unwrap()
        .replace(|_, target| fill(target, 3))
        .unwrap();
    drop(dirty);
    assert_eq!(pool.counters().dirty_frames(), 1);
    assert_eq!(
        window(&pool),
        (16, 1),
        "a dirty unpinned frame is not linked"
    );
    let repinned = expect_hit(&pool, &write, dirty_key);
    assert_eq!(window(&pool), (16, 1));
    drop(repinned);
    assert_eq!(window(&pool), (16, 1));
}
