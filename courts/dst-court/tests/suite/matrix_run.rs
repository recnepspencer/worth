//! Runs one simulator's seed matrix as a test: a failing seed fails the
//! test with its replayable report, and a passing run logs its coverage.

use dst_court::{Executed, Matrix, Trace};

pub(super) fn run_matrix(matrix: &Matrix, simulate: impl Fn(u64, usize, &mut Trace)) -> Executed {
    match matrix.run(simulate) {
        Ok(executed) => {
            eprintln!("{executed}");
            executed
        }
        Err(failure) => panic!("{failure}"),
    }
}
