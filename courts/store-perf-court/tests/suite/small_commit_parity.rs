//! A small commit pays nothing for chunking. A home hands the store its
//! encoded records owned (`assign_owned_with_blobs`), then makes them
//! durable; for 1 KiB and 10 KiB records that path allocates exactly what
//! a borrowed single-record commit allocates, the 10 KiB record no more
//! than the 1 KiB one, and the media see the single-frame layout: one
//! append of a 24-byte header plus the payload, one sync and one manifest
//! publication per commit.

use store_perf_court::allocations_during;
use worth_store::{MediaCounterSnapshot, PendingCommit, RamDisk, RamMedia, Store};

use crate::config;

const SIZES: [usize; 2] = [1 << 10, 10 << 10];
const WARM: usize = 8;
const ROUNDS: usize = 32;
/// One 64-byte ping-pong durable_tail slot per publication.
const TAIL_SLOT_BYTES: u64 = 64;

fn open() -> Store {
    Store::open(RamMedia::new(&RamDisk::new()), config())
        .unwrap()
        .0
}

/// Allocations of one commit: its assignment and its flush, apart.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Cost {
    assign: u64,
    flush: u64,
}

/// One commit of `record`, owned as a home's cut hands it over or borrowed
/// as `Store::commit_batch` does. The record exists before counting starts.
fn commit(store: &Store, record: Vec<u8>, owned: bool) -> Cost {
    let (pending, assign) = if owned {
        let records = vec![record];
        allocations_during(|| {
            store.assign_owned_with_blobs(records, &[], worth_store::AdmissionClass::Normal)
        })
    } else {
        allocations_during(|| {
            store.assign_with_blobs(
                &[record.as_slice()],
                &[],
                worth_store::AdmissionClass::Normal,
            )
        })
    };
    let pending: PendingCommit<()> = pending.unwrap();
    let (durable, flush) = allocations_during(|| store.make_durable(pending));
    durable.unwrap();
    Cost { assign, flush }
}

/// The steady cost of `len`-byte commits along one path, and the media
/// those `ROUNDS` commits spent.
fn steady(len: usize, owned: bool) -> (Vec<Cost>, MediaCounterSnapshot) {
    let store = open();
    for round in 0..WARM {
        commit(&store, vec![round as u8; len], owned);
    }
    let before = store.media_counters();
    let costs = (0..ROUNDS)
        .map(|round| commit(&store, vec![round as u8; len], owned))
        .collect();
    (costs, store.media_counters().since(&before))
}

#[test]
fn owned_small_commits_allocate_and_write_exactly_as_borrowed_single_frame_commits() {
    let mut per_size = Vec::new();
    for len in SIZES {
        let (owned, owned_media) = steady(len, true);
        let (borrowed, borrowed_media) = steady(len, false);
        assert_eq!(owned, borrowed, "{len} B: owned vs borrowed allocations");
        assert_eq!(
            owned_media, borrowed_media,
            "{len} B: owned vs borrowed media"
        );
        // Assignment copies into the warm tail buffer: nothing to allocate.
        assert!(
            owned.iter().all(|cost| cost.assign == 0),
            "{len} B: {owned:?}"
        );
        let rounds = ROUNDS as u64;
        assert_eq!(
            owned_media.writes,
            2 * rounds,
            "{len} B: one WAL append + one durable_tail slot write per commit"
        );
        assert_eq!(
            owned_media.full_syncs,
            2 * rounds,
            "{len} B: one WAL sync + one durable_tail sync per commit"
        );
        assert_eq!(
            owned_media.atomic_replaces, 0,
            "{len} B: zero manifest replaces"
        );
        assert_eq!(
            owned_media.write_bytes,
            rounds * (24 + len as u64 + TAIL_SLOT_BYTES),
            "{len} B: one 24-byte frame header + 64-byte tail slot per record"
        );
        per_size.push(owned);
    }
    // 10x the bytes, not one allocation more. Amortized growth of the
    // store's own bookkeeping may land a round earlier or later, so the
    // rounds compare in total and at their worst.
    let total = |costs: &[Cost]| costs.iter().map(|c| c.assign + c.flush).sum::<u64>();
    let worst = |costs: &[Cost]| costs.iter().map(|c| c.assign + c.flush).max();
    assert_eq!(total(&per_size[0]), total(&per_size[1]), "1 KiB vs 10 KiB");
    assert_eq!(worst(&per_size[0]), worst(&per_size[1]), "1 KiB vs 10 KiB");
}
