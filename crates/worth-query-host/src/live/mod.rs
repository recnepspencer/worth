//! The one live primitive. A live handle follows one branch as one
//! principal sees it through a [`LiveCursor`] and answers each poll with a
//! [`Frame`]: `Reset` with the whole of what it serves, `Delta` with what
//! changed since the last frame, `Pending` while its pace holds a change
//! back, `Quiet` when nothing changed. `Session::live` serves a declared
//! query's first page (row deltas `Enter`, `Update` with only the fields
//! whose disclosure changed, `Leave`), optionally folding an integer or
//! counter field over every row the query admits, or serves those rows
//! folded per value of a key field instead (`GroupDelta`s), and wakes only
//! for commits changing a field it reads;
//! `Session::changes` serves every program row that changed. Both wake the
//! caller through `on_dirty` when a commit the principal may observe lands
//! or its authority moves, and neither serves anything decided under
//! authority since revoked.

mod admitted;
mod changes;
mod commits;
mod controller;
mod cursor;
mod delta;
mod demand;
mod display;
pub use display::{Accepted, DisplayChange, DisplayFrame, DisplayStep, LiveDisplay, Offer};
mod fold;
mod grouped;
mod page;
mod ranked;
mod record;
mod reduce;
mod relation_fold;
mod relayed;
pub use relation_fold::LiveFold;
mod settled;
pub use settled::{LiveSettled, SettledDelta};

use worth_query_decl::lowering::FieldType;
use worth_query_decl::Counter;
use worth_signal::{Temporal, Tick, TickSpan};

pub use changes::Changes;
pub use commits::CommitWatch;
pub use controller::LiveStreamController;
pub(crate) use cursor::LiveCursor;
pub use cursor::LiveDelivery;
pub use delta::{FieldPatch, RowDelta};
pub use grouped::{GroupBy, GroupDelta, GroupFrame, Grouped};
pub use page::{Folded, Live, PageFrame, Paged, Unfolded};
pub use record::RecordWatch;
pub use reduce::Aggregate;
pub use relayed::RelayedPage;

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
    /// Poll at `until` on the monotonic microsecond clock for a paced change or retry.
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
    /// Buckets of a grouped view the last evaluation changed: at most two
    /// per changed row, or every bucket held before or after a rebuild;
    /// always 0 for a view that is not grouped.
    pub last_buckets_touched: u64,
    /// Number of row contributions changed in the last evaluation.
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

/// A field a live query folds: an integer, or a counter, whose total it
/// folds.
// v2-guard: law-trait
pub trait Foldable: FieldType + sealed::Folds {}

impl Foldable for i64 {}
impl Foldable for Counter {}

mod sealed {
    /// Closes [`Foldable`](super::Foldable) to the integer field types.
    // v2-guard: law-trait
    pub trait Folds {}

    impl Folds for i64 {}
    impl Folds for worth_query_decl::Counter {}

    /// Closes [`Paged`](super::Paged) to the live queries serving a page.
    // v2-guard: law-trait
    pub trait Paged {}

    impl Paged for super::Unfolded {}
    impl Paged for super::Folded {}
}
