//! The authorization vocabulary and the seam its facts are read through.

mod ability;
mod grant;
mod grant_bounds;
mod purpose;
mod reader;
mod rights;
mod rows;
mod value_order;

pub use ability::{Ability, AbilityId};
pub use grant::{Grant, GrantEffect, GrantParts, GrantTarget};
pub use purpose::PurposeId;
pub use reader::{FactReader, PrincipalStatus, Witnessing};
pub(crate) use rights::find;
pub use rights::{effective_rights, may_ever_hold, plugin_forbidden_rights, Rights};
pub use rows::{FieldRef, RelationKind, RowRef};
pub(crate) use value_order::compare_values;
