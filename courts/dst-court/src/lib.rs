//! Deterministic simulation testing (DST) for the WORTH v2 core, in the
//! style of FoundationDB's simulator: every simulator drives a real public
//! API through long randomized operation sequences, injects faults through
//! the core's own seams, and checks an independent oracle after every step.
//!
//! [`Rng`] is the only source of randomness, so a [`Matrix`] seed replays
//! bit-for-bit: `WORTH_DST_SEED=<u64> cargo test --release -p dst-court <sim>`.
//! A failure prints the seed, the step and the [`Trace`] of operations.

mod fault_node_store;
mod matrix;
mod rng;
mod trace;

pub use fault_node_store::{Fault, FaultNodeStore, PageId};
pub use matrix::{Executed, Matrix, MatrixFailure};
pub use rng::{Rng, SplitMix64};
pub use trace::Trace;
