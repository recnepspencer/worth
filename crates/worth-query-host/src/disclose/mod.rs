//! Disclosure of rows: one entity row as one principal observes it at one
//! pinned commit, decoded field by field against the program. Reads and
//! queries both stand on it; neither reaches the other.

mod entity;

use std::sync::Arc;

use worth_id::EntityId;
use worth_relational::ReadView;

pub use entity::DisclosedEntity;
pub(crate) use entity::{disclose_row, disclosed_cell, record_slots, slots_of, Slots};

use crate::home::Core;

/// What a pinned snapshot holds: the home, the immutable view and the
/// principal it discloses to.
pub(crate) struct Pinned {
    pub(crate) core: Arc<Core>,
    pub(crate) view: ReadView,
    pub(crate) principal: EntityId,
}
