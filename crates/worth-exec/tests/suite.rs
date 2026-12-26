//! Deterministic work through the crate's public API.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::as_conversions,
    reason = "tests assert on fixed fixtures; a panic is the failure report"
)]
mod suite {
    mod budgets;
    mod cancellation;
    mod exec_vectors;
    mod execution_stops;
    mod feature_waves;
    mod fork_join;
    mod helper_threads;
    mod map_ordered;
    mod nested_budgets;
    mod ordered_boundaries;
    mod persistent_workers;
    mod reduce;
    mod reduction_prefix;
    mod reduction_tree;
    mod span_accounting;
    mod wave_settlement;
    mod worker_lease;
}

use std::num::{NonZeroU64, NonZeroUsize};
use worth_exec::{ChargedBytes, ExecutionBudget, ExecutionRequestPolicy};

/// A budget of these ceilings, an absent one at the largest a budget holds.
/// Every ceiling a caller sets is positive.
pub fn budget(work_units: Option<u64>, charged_bytes: Option<ChargedBytes>) -> ExecutionBudget {
    let ceiling = |ceiling: Option<u64>| NonZeroU64::new(ceiling.unwrap_or(u64::MAX)).unwrap();
    ExecutionBudget::bounded(
        ceiling(work_units),
        ceiling(charged_bytes.map(ChargedBytes::get)),
    )
}

/// Serial first, then parallel policies of several widths.
pub fn policies() -> [ExecutionRequestPolicy; 4] {
    let automatic =
        |workers| ExecutionRequestPolicy::Automatic(NonZeroUsize::new(workers).unwrap());
    [
        ExecutionRequestPolicy::Serial,
        automatic(2),
        automatic(3),
        automatic(8),
    ]
}

/// A caller's own failure, carrying the item it came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Work(worth_exec::Error),
    Item(usize),
}

impl From<worth_exec::Error> for Failure {
    fn from(error: worth_exec::Error) -> Self {
        Self::Work(error)
    }
}
