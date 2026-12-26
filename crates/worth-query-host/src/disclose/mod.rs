//! Disclosure of rows: one entity row as one principal observes it at one
//! pinned commit, decoded field by field against the program. Reads and
//! queries both stand on it; neither reaches the other.

mod entity;
mod pinned;
mod probe;
mod revision;

pub use entity::DisclosedEntity;
pub(crate) use entity::{
    decode, disclose_fields, disclose_ordered, disclose_rows, disclose_scan, observed, projected,
    record_slots, Slots,
};
pub(crate) use pinned::{again, Pinned};
pub(crate) use probe::{candidates, probe};
pub use revision::FieldRevision;
pub use worth_query_decl::IndexProbe;
