//! The three-way gate a condition puts in front of an evaluation.

use crate::time::Tick;

/// Whether a gated node may evaluate now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gate {
    /// Evaluate now.
    Eligible,
    /// Do not evaluate: keep the current value and wait for nothing.
    Suppressed,
    /// Do not evaluate yet: keep the current value and ask again at `until`.
    Deferred { until: Tick },
}
