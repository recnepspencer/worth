//! Disclosure of rows: one entity row as one principal observes it at one
//! pinned commit, decoded field by field against the program. Reads and
//! queries both stand on it; neither reaches the other.

mod entity;
mod probe;

pub use entity::DisclosedEntity;
pub(crate) use entity::{
    decode, disclose_fields, disclose_rows, disclose_scan, projected, record_slots, row_read, Slots,
};
pub(crate) use probe::{candidates, probe};
