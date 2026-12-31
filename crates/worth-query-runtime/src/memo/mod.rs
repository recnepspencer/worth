//! Resident values, admission and durable bindings.
mod backing;
mod cached;
mod checked;
pub use cached::{Cached, Witness};
mod entry;
mod previewed;
pub use previewed::{Answer, Answers};
mod resident;
pub use resident::{Recording, Reservation};
mod stats;

pub use stats::{Completion, ProducerStats, ReadingStats, SampleOrigin, Samples, Selection};
mod store;
pub(crate) mod stored;

pub use store::{FlightKey, Landed, Leader, Lookup, MemoBudget, MemoStats, MemoStore};
pub use stored::{
    decode as stored_decode, encode as stored_encode, generation as stored_generation,
    metadata as stored_metadata, producer as stored_producer, stamp as stored_stamp,
    standing_under as stored_standing_under, Demand as StoredDemand,
    GestureOffer as StoredGestureOffer, GestureSlots as StoredGestureSlots, Input as StoredInput,
    MemoBinding as StoredMemoBinding,
};
