//! A drag gesture forks the graph for every pointer move. A fork must cost
//! the same whatever the row count, and far less than copying the graph.

use std::time::Duration;

use crate::{alone, before, optimized, per_run, Drag, PerRun};

const ROUNDS: u32 = 2_000;

fn fork_cost(rows: u64) -> (PerRun, PerRun) {
    let drag = Drag::new(rows);
    let mut forks = Vec::with_capacity(ROUNDS as usize);
    let fork = per_run(ROUNDS, |_| forks.push(drag.graph.clone()));
    drop(forks);
    let input = drag.inputs[3];
    let step = per_run(ROUNDS, |round| {
        let mut fork = drag.graph.clone();
        Drag::step(&mut fork, drag.seq + 1, input, 1_000 + i64::from(round));
    });
    (fork, step)
}

#[test]
fn branch_fork_cost_is_flat_in_row_count() {
    let _alone = alone();
    let (small_fork, small_step) = fork_cost(1_000);
    let (large_fork, large_step) = fork_cost(50_000);
    eprintln!("fork 1k rows:  {small_fork:?}");
    eprintln!("fork 50k rows: {large_fork:?}");
    eprintln!("fork+drag step 1k rows:  {small_step:?}");
    eprintln!("fork+drag step 50k rows: {large_step:?}");
    assert_eq!(small_fork.allocations, large_fork.allocations);
    assert_eq!(small_fork.bytes, large_fork.bytes);
    assert_eq!(small_step.allocations, large_step.allocations);
    if optimized() {
        assert!(large_fork.allocations * 100 <= before::FORK_ALLOCATIONS);
        assert!(large_fork.bytes * 100 <= before::FORK_BYTES);
        assert!(large_step.allocations * 4 <= before::FORK_STEP_ALLOCATIONS);
        assert!(large_fork.time <= small_fork.time * 4 + Duration::from_micros(1));
    }
}
