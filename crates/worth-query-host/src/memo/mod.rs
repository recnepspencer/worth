//! Resident values, admission and durable bindings.
mod backing;
mod cached;
mod checked;
pub(crate) use cached::{Cached, Demands, Witness};
mod entry;
mod previewed;
pub(crate) use previewed::{Answer, Answers};
mod resident;
pub(crate) use resident::{Recording, Reservation};
mod stats;

pub use stats::{ProducerStats, ReadingStats, SampleOrigin};
pub(crate) use stats::{Samples, Selection};
mod store;
pub(crate) mod stored;

pub(crate) use store::{FlightKey, Landed, Lookup, MemoStore, Staged};
pub use store::{MemoBudget, MemoStats};
