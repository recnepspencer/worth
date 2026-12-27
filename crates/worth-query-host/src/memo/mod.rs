//! Resident values, admission and durable bindings.
mod backing;
mod entry;
mod previewed;
pub(crate) use previewed::{include, Answer, Answers};
mod resident;
pub(crate) use resident::{Recording, Reservation};
mod stats;

pub(crate) use stats::Selection;
pub use stats::{ProducerStats, ReadingStats};
mod store;
pub(crate) mod stored;

pub(crate) use store::{Cached, FlightKey, Landed, Lookup, MemoStore, Staged, Witness};
pub use store::{MemoBudget, MemoStats};
