//! The one live primitive. A live handle follows one branch as one
//! principal sees it through a [`LiveCursor`] and answers each poll with a
//! [`Frame`]: `Reset` with the whole of what it serves, `Delta` with what
//! changed since the last frame, `Pending` while its pace holds a change
//! back, `Quiet` when nothing changed. `Session::live` serves a declared
//! query's first page (row deltas `Enter`, `Update`, `Leave`), optionally
//! folding an integer field over every row the query admits;
//! `Session::changes` serves every program row that changed. Both wake the
//! caller through `on_dirty` when a commit the principal may observe lands
//! or its authority moves, and neither serves anything decided under
//! authority since revoked.

mod changes;
mod cursor;
mod fold;
mod pacer;
mod page;
mod reduce;

use worth_signal::{Temporal, Tick, TickSpan};

pub use changes::Changes;
pub(crate) use cursor::LiveCursor;
pub use page::{Folded, Live, PageFrame, RowDelta, Unfolded};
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
