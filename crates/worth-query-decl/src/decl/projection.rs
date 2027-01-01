//! `RowSelection`: a typed subset of one entity's fields, read through
//! their own aspects and nothing else.

use worth_value::Value;

use super::entity::WorthEntity;
use crate::Error;

/// A projection of entity [`RowSelection::Of`]: each field is the
/// entity's field of the same name and type, checked when it compiles.
// v2-guard: law-trait
pub trait RowSelection: Sized + 'static {
    type Of: WorthEntity;

    /// The projected fields' positions in the entity's declared fields, in
    /// the projection's own order.
    const FIELDS: &'static [usize];

    /// The projection of `slots`, one per projected field in order.
    fn from_slots(slots: &[Option<Value>]) -> Result<Self, Error>;
}

/// Proof that sorting a selection can use the projected value without a second fetch.
// v2-guard: law-trait
pub trait SelectedField<T, const I: u16>: RowSelection {
    fn selected(&self, field: crate::row::FieldRef<Self::Of, T, I>) -> &T;
}
