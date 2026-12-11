//! Disclosure of rows: one entity row as one principal observes it at one
//! pinned commit, decoded field by field against the program. Reads and
//! queries both stand on it; neither reaches the other.

mod entity;
mod pinned;

pub use entity::DisclosedEntity;
pub(crate) use entity::{
    disclose_fields, disclose_ordered, disclose_rows, disclosed_cell, observed, projected,
    record_slots, Slots,
};
pub(crate) use pinned::Pinned;
