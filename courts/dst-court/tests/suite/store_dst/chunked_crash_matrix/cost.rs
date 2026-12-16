//! The seeded home swept wider on request: commits of 17 to 20 MiB, past
//! the old 16 MiB ceiling and five frames long, over longer runs. Run with
//! `cargo nextest run -p dst-court --cargo-profile release --run-ignored
//! only -E 'test(/chunked_crash_matrix::cost::/)'`; `WORTH_DST_SEEDS=256`
//! widens the soak, and the ten-thousand-seed sweep keeps a three-frame
//! commit so a release run finishes within its timeout.

use dst_court::Matrix;

use super::world::MIB;
use super::{run_matrix, World};

/// Sixty-four seeds of twenty-four steps, each meeting up to two commits
/// past the old ceiling.
#[test]
#[ignore = "chunked home DST cost sweep: 64 to 256 seeds"]
fn chunked_home_dst_wide() {
    const MATRIX: Matrix = Matrix::new("chunked_home_dst_wide", 64, 24);
    run_matrix(&MATRIX, |seed, steps, trace| {
        World::new(seed, 2, 17 * MIB).run(steps, trace);
    });
}

/// Ten thousand seeds of the fast matrix's shape.
#[test]
#[ignore = "chunked home DST cost sweep: 10,000 seeds, release only"]
fn chunked_home_dst_ten_thousand() {
    const MATRIX: Matrix = Matrix::new("chunked_home_dst_ten_thousand", 10_000, 10);
    run_matrix(&MATRIX, |seed, steps, trace| {
        World::new(seed, (seed % 2) as usize, 9 * MIB).run(steps, trace);
    });
}
