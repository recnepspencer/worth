//! Resident values, admission and durable bindings.
mod entry;
mod resident;
pub(crate) use resident::{Recording, Reservation};
mod stats;
mod tail;
pub(crate) use stats::Selection;
pub use stats::{ProducerStats, ReadingStats};
mod store;
pub(crate) mod stored;

pub(crate) use store::{Cached, FlightKey, Landed, Lookup, MemoStore, Staged, Witness};
pub use store::{MemoBudget, MemoStats};
pub(crate) use tail::{MemoField, Probe};
