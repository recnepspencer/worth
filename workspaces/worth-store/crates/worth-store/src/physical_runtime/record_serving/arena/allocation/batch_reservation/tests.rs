use super::*;
use crate::physical_runtime::record_serving::arena::ExtentArenaCapacity;

const PAGE: u64 = 4096;

#[test]
fn full_index_refuses_even_an_exact_fit_in_an_existing_free_range() {
    let mut owner =
        ExtentArenaAllocationOwner::new(ExtentArenaCapacity::DEFAULT, PAGE, 1, 2).unwrap();
    let free = ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), 0, PAGE).unwrap();
    owner.restore_free_range(free).unwrap();

    assert_eq!(
        owner.reserve_batch(&[PAGE], true),
        Err(ArenaAllocationDenial::RangeBudget {
            required: 2,
            maximum: 1
        })
    );
    assert_eq!(owner.reserve_batch(&[], true).unwrap(), []);
    assert_eq!(owner.reserve(PAGE).unwrap().1, free);
}

#[test]
fn each_fresh_tail_consumes_headroom_and_failed_batches_restore_frontiers() {
    let capacity = ExtentArenaCapacity::DEFAULT;
    let mut owner = ExtentArenaAllocationOwner::new(capacity, PAGE, 3, 1).unwrap();
    let wide = capacity.get() - PAGE;
    assert_eq!(
        owner.reserve_batch(&[wide, wide], true),
        Err(ArenaAllocationDenial::RangeBudget {
            required: 4,
            maximum: 3
        })
    );
    assert_eq!(owner.range_occupancy(), (0, 3));
    assert_eq!(owner.next_arena, 1);
    assert_eq!(owner.reserve_batch(&[wide, PAGE], true).unwrap().len(), 2);
}

#[test]
fn seeded_batches_never_admit_extents_beyond_live_headroom() {
    let capacity = ExtentArenaCapacity::DEFAULT;
    let seeds = std::env::var("WORTH_STORE_WORKER_SEEDS")
        .ok()
        .map_or(256, |value| value.parse().expect("positive seed count"));
    for seed in 0..seeds {
        let occupied = seed % 4;
        let extents = 1 + (seed / 4) % 3;
        let wide = (seed / 12) % 2 == 0;
        let mut owner = ExtentArenaAllocationOwner::new(capacity, PAGE, 3, 4).unwrap();
        let mut trace = vec![range_state("start", 0, 0, 0, 0, false)];
        for id in 1..=occupied {
            let range =
                ExtentArenaRange::new(ExtentArenaId::new(id as u64).unwrap(), 0, PAGE).unwrap();
            owner.restore_free_range(range).unwrap();
            trace.push(range_state(
                "occupy",
                owner.range_occupancy().0,
                0,
                0,
                0,
                false,
            ));
        }
        let bytes = if wide { capacity.get() - PAGE } else { PAGE };
        let needed_fresh_tails = if wide {
            extents
        } else {
            usize::from(extents > occupied)
        };
        let admitted = owner.reserve_batch(&vec![bytes; extents], true).is_ok();
        assert_eq!(
            admitted,
            occupied + extents + needed_fresh_tails <= 3,
            "seed {seed}"
        );
        let after = owner.range_occupancy().0;
        assert!(
            admitted || after == occupied,
            "denied claims changed occupancy, seed {seed}"
        );
        trace.push(range_state(
            "reserve",
            after,
            extents,
            needed_fresh_tails,
            after - occupied,
            admitted,
        ));
        if let Some(directory) = std::env::var_os("WORTH_STORE_WORKER_ITF_DIR") {
            let trace = serde_json::json!({ "vars": ["event", "parked", "handles", "exited", "failed",
                "occupied", "extents", "tails", "growth", "accepted"], "states": trace });
            let path = std::path::PathBuf::from(directory).join(format!("ranges_{seed}.itf.json"));
            std::fs::write(path, trace.to_string()).unwrap();
        }
    }
}

fn range_state(
    event: &str,
    occupied: usize,
    extents: usize,
    tails: usize,
    growth: usize,
    accepted: bool,
) -> serde_json::Value {
    serde_json::json!({
        "event": event, "parked": -1, "handles": -1, "exited": -1,
        "failed": 0, "occupied": occupied, "extents": extents, "tails": tails,
        "growth": growth, "accepted": accepted,
    })
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "arena allocator unit court; two scoped workers race for the final batch headroom"
)]
fn racing_batches_cannot_both_claim_the_same_headroom() {
    use crate::physical_runtime::record_serving::arena::ArenaReservation;
    use std::sync::{Barrier, Mutex};

    let capacity = ExtentArenaCapacity::DEFAULT;
    let owner = std::sync::Arc::new(Mutex::new(
        ExtentArenaAllocationOwner::new(capacity, PAGE, 2, 1).unwrap(),
    ));
    let start = Barrier::new(2);
    let lengths = [capacity.get() / 2];
    let outcomes = std::thread::scope(|scope| {
        let reserve = || {
            start.wait();
            ArenaReservation::reserve_batch(&owner, &lengths, true)
        };
        let first = scope.spawn(reserve);
        let second = scope.spawn(reserve);
        [first.join().unwrap(), second.join().unwrap()]
    });
    assert_eq!(outcomes.iter().filter(|result| result.is_ok()).count(), 1);
    assert!(outcomes.iter().any(|result| matches!(
        result,
        Err(ArenaAllocationDenial::RangeBudget {
            required: 3,
            maximum: 2
        })
    )));
}
