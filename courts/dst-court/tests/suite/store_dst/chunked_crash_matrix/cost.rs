//! The seeded home swept wider on request: commits of 17 to 20 MiB, past
//! the old 16 MiB ceiling and five frames long, over longer runs. Run with
//! `cargo nextest run -p dst-court --cargo-profile release --run-ignored
//! only -E 'test(/chunked_crash_matrix::cost::/)'`; `WORTH_DST_SEEDS=256`
//! widens the soak. Each sweep fails unless its seeds met a `Begin` frame
//! on the log, a fault inside a commit and a multipart replica transfer.

use dst_court::Matrix;

use super::seeded::sweep_seeds;
use super::world::MIB;

/// Sixty-four seeds of twenty-four steps, each meeting up to two commits
/// past the old ceiling.
#[test]
#[ignore = "chunked home DST cost sweep: 64 to 256 seeds"]
fn chunked_home_dst_wide() {
    const MATRIX: Matrix = Matrix::new("chunked_home_dst_wide", 64, 24);
    sweep_seeds(&MATRIX, |_| 2, 17 * MIB);
}

/// Ten thousand seeds of the fast matrix's shape: one seed in four meets a
/// chunked commit of at least five frames.
#[test]
#[ignore = "chunked home DST cost sweep: 10,000 seeds, release only"]
fn chunked_home_dst_ten_thousand() {
    const MATRIX: Matrix = Matrix::new("chunked_home_dst_ten_thousand", 10_000, 10);
    sweep_seeds(&MATRIX, super::chunked_seeds, 17 * MIB);
}
