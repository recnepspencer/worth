//! The tier-two memo's state: resident outputs bounded by a budget, and
//! the footprint versions their keys are built from. Pure bookkeeping: it
//! reads no rows and decides no disclosure; the read side computes keys
//! and diffs and hands them in.

mod store;
mod versions;

pub(crate) use store::MemoStore;
pub use store::{MemoBudget, MemoStats};
pub(crate) use versions::{FootprintClock, Versions};

/// Whether a memoized reading ran its producer or reused a recorded
/// output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoTag {
    Produced,
    Reused,
}
