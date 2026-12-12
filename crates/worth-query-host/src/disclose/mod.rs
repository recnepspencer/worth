//! Disclosure of rows: one entity row as one principal observes it at one
//! pinned commit, decoded field by field against the program. Reads and
//! queries both stand on it; neither reaches the other.

mod entity;
mod pinned;
mod probe;

pub use entity::DisclosedEntity;
pub(crate) use entity::{
    decode, disclose_fields, disclose_ordered, disclose_rows, disclose_scan, disclosed_cell,
    observed, projected, record_slots, Slots,
};
pub use pinned::FieldRevision;
pub(crate) use pinned::Pinned;
pub use probe::IndexProbe;
pub(crate) use probe::{probe, Predicate};
