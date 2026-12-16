//! The chunked store simulation swept across record sizes many MiB past
//! one frame, each size class its own test, so nextest times the cost of
//! recovery, crash cuts and checkpoints over large chunked records per
//! size. The sweep runs on request: `cargo nextest run -p dst-court
//! --run-ignored only -E 'test(/store_dst_chunked_cost/)'`, widened with
//! `WORTH_DST_SEEDS=64` (or 256) for a soak; 64 seeds take 3.5 to 7.5
//! minutes per size in the test profile.

use super::chunked::{Mix, FRAME_LIMIT};
use super::{run_matrix, simulate_with, Matrix};

/// Every other step a chunked commit `extra` bytes past one frame.
/// The seed picks where its rotation through the plain commit and the cuts
/// starts, as in the default matrix.
fn sweep(matrix: &Matrix, extra: u64) {
    run_matrix(matrix, |seed, steps, trace| {
        let mix = Mix {
            one_in: 2,
            first: (seed % 4) as usize,
            small: (extra, extra + 1),
            medium: (extra, extra + (1 << 20)),
        };
        simulate_with(seed, steps, trace, Some(mix))
    });
}

#[test]
#[ignore = "multi-MiB chunked DST cost sweep"]
fn store_dst_chunked_cost_24_mib() {
    const MATRIX: Matrix = Matrix::new("store_dst_chunked_cost_24_mib", 1, 10);
    sweep(&MATRIX, (24 << 20) - FRAME_LIMIT as u64);
}

#[test]
#[ignore = "multi-MiB chunked DST cost sweep"]
fn store_dst_chunked_cost_40_mib() {
    const MATRIX: Matrix = Matrix::new("store_dst_chunked_cost_40_mib", 1, 10);
    sweep(&MATRIX, (40 << 20) - FRAME_LIMIT as u64);
}

#[test]
#[ignore = "multi-MiB chunked DST cost sweep"]
fn store_dst_chunked_cost_64_mib() {
    const MATRIX: Matrix = Matrix::new("store_dst_chunked_cost_64_mib", 1, 10);
    sweep(&MATRIX, (64 << 20) - FRAME_LIMIT as u64);
}
