//! The tier-two memo's state: resident outputs bounded by a budget, and
//! the footprint versions their keys are built from. Pure bookkeeping: it
//! reads no rows and decides no disclosure; the read side computes keys
//! and diffs and hands them in.

mod clock;
mod dependency;
mod stats;
pub use stats::ProducerStats;
pub(crate) use stats::Selection;
mod store;
pub(crate) mod stored;
mod versions;
mod waits;

pub(crate) use clock::{Audience, FootprintClock};
pub(crate) use dependency::{Dependency, Selector};
pub(crate) use store::{Cached, FlightKey, Lookup, MemoStore};
pub use store::{MemoBudget, MemoStats};
pub(crate) use versions::{Cell, Changes, Versions};
