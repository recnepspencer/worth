//! Resident values, admission and durable bindings.
mod backing;
mod cached;
mod checked;
pub(crate) use cached::{Cached, Witness};
mod entry;
mod previewed;
pub(crate) use previewed::{Answer, Answers};
mod resident;
pub(crate) use resident::{Recording, Reservation};
mod stats;

pub(crate) use stats::{Completion, Samples, Selection};
pub use stats::{ProducerStats, ReadingStats, SampleOrigin};
mod store;
pub(crate) mod stored;

pub(crate) use store::{FlightKey, Landed, Leader, Lookup, MemoStore};
pub use store::{MemoBudget, MemoStats};
