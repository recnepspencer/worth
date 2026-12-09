//! Hot settlement on an unforked graph: one input moves per commit and the
//! eager cone settles. The fork split must not slow it down.

use crate::{alone, before, optimized, per_run, timed, Drag};

const ROUNDS: u32 = 2_000;

#[test]
fn hot_settle_throughput_holds_on_an_unforked_graph() {
    let _alone = alone();
    let mut drag = Drag::new(50_000);
    let inputs = drag.inputs.clone();
    let mut evaluated = 0;
    let mut seq = drag.seq;
    let settle = per_run(ROUNDS, |round| {
        seq += 1;
        let input = inputs[round as usize % inputs.len()];
        evaluated += Drag::step(&mut drag.graph, seq, input, 7 + i64::from(round));
    });
    eprintln!(
        "hot settle 50k rows: {settle:?}, {} evaluations per settle",
        evaluated / u64::from(ROUNDS)
    );
    assert_eq!(evaluated / u64::from(ROUNDS), 30);
    if optimized() {
        assert!(settle.allocations <= before::HOT_SETTLE_ALLOCATIONS);
        assert!(settle.bytes <= before::HOT_SETTLE_BYTES);
    }
    if timed() {
        assert!(settle.time * 2 <= before::HOT_SETTLE_TIME * 3);
    }
}
