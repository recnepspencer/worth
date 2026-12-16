//! The 1x vs 10x gate at release scale: 10 against 100 entities of 20 MiB
//! spilled shells, 200 MiB against 2 GiB, behind 1, 10 and 100 checkpoints
//! and a cold reopen. Run with `cargo nextest run --cargo-profile release
//! -p store-perf-court --test suite --run-ignored only -E
//! 'test(/chunked_wal_scaling::cost::/)'`.

use super::scaling::{assert_flat, probes};

#[test]
#[ignore = "release gate: 2 GiB of spilled shells behind 100 checkpoints"]
fn two_gibibytes_of_spilled_shells_cost_a_small_read_or_commit_nothing() {
    let small = probes("scaling-cost-1x", 10, 20 << 20);
    let large = probes("scaling-cost-10x", 100, 20 << 20);
    assert_flat(&small, &large);
}
