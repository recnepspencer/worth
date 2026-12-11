//! The one live primitive. A live handle follows one branch as one
//! principal sees it through a [`LiveCursor`] and answers each poll with a
//! [`Frame`]: `Reset` with the whole of what it serves, `Delta` with what
//! changed since the last frame, `Pending` while its pace holds a change
//! back, `Quiet` when nothing changed. `Session::live` serves a declared
//! query's first page (row deltas `Enter`, `Update` with only the fields
//! whose disclosure changed, `Leave`), optionally folding an integer field
//! over every row the query admits, and wakes only for commits changing a
//! field the query reads;
//! `Session::changes` serves every program row that changed. Both wake the
//! caller through `on_dirty` when a commit the principal may observe lands
//! or its authority moves, and neither serves anything decided under
//! authority since revoked.

mod admitted;
mod changes;
mod cursor;
mod delta;
mod fold;
mod pacer;
mod page;
mod reduce;

use worth_signal::{Temporal, Tick, TickSpan};

pub use changes::Changes;
pub(crate) use cursor::LiveCursor;
pub use delta::{FieldPatch, RowDelta};
pub use page::{Folded, Live, PageFrame, Unfolded};
pub use reduce::Aggregate;

/// What one poll of a live handle delivered.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Frame<R, D> {
    /// The whole of what the handle serves: its first delivery, or one
    /// that cannot be told as a change of the last (a live page whose rows
    /// reordered; a change stream that fell behind, with the commits it
    /// missed). Replace what the last frames built.
    Reset(R),
    /// What changed since the last frame.
    Delta(D),
    /// A change is waiting for the pace to let it through at `until`.
    Pending { until: Tick },
    /// Nothing changed that the handle has not delivered.
    Quiet,
}

/// What a live query has cost, as its principal observes it: commits
/// outside what it reads or may see are never counted.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LiveStats {
    /// How many times the query was evaluated.
    pub evaluations: u64,
    /// How many wakes it delivered through `on_dirty`.
    pub wakes_delivered: u64,
    /// Rows the last evaluation re-read: those changed since the one
    /// before, or every row it admits when it rebuilt.
    pub last_rows_touched: u64,
    /// Work units the last evaluation spent folding: one per tree node it
    /// re-reduced, so one over `k` changed rows of `N` spends `O(k log N)`.
    pub fold_work: u64,
    /// Whether the last evaluation rebuilt every row rather than moving
    /// the changed ones.
    pub used_bulk_rebuild: bool,
}

/// When a live query re-evaluates after a change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pace(Option<Temporal>);

impl Pace {
    /// At the first poll after each change.
    pub const fn immediate() -> Self {
        Self(None)
    }

    /// Once changes have been quiet for `quiet`: every change restarts it.
    pub const fn debounce(quiet: TickSpan) -> Self {
        Self(Some(Temporal::Debounce(quiet)))
    }

    /// At most once per `window`; a leading throttle evaluates the first
    /// change at once, a trailing one at the end of its window.
    pub const fn throttle(window: TickSpan, leading: bool) -> Self {
        Self(Some(Temporal::Throttle { window, leading }))
    }
}
