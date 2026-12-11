//! What an interval does about ticks it missed while nobody asked.

use crate::time::{Tick, TickSpan};

/// How an interval whose due tick passed long ago catches up.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MissedTicks {
    /// Fire once for every missed period, one per evaluation.
    CatchUpAll,
    /// Skip all but the latest missed period, then fire for it.
    SkipToLatest,
    /// Fire once now for every missed period together.
    #[default]
    CollapseToOne,
}

impl MissedTicks {
    /// The next due tick after firing for `due` at `now`, and how many
    /// periods that skips.
    pub(super) fn successor(self, period: TickSpan, due: Tick, now: Tick) -> (Tick, u64) {
        let elapsed = now.get().saturating_sub(due.get()) / period.get();
        let skipped = match self {
            Self::CatchUpAll => 0,
            Self::SkipToLatest => elapsed.saturating_sub(1),
            Self::CollapseToOne => elapsed,
        };
        let next = due.after(period.times(skipped.saturating_add(1)));
        (next, skipped)
    }
}
