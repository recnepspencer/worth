//! `RowSelection`: a typed subset of one entity's fields, read through
//! their own aspects and nothing else.

use crate::{
    field::FieldType,
    row::{disclosed_slot, Disclosed},
};
use worth_authz::DisclosedField;

/// T requires disclosure. Disclosed<T> preserves a refusal at this slot.
// v2-guard: law-trait
pub trait ProjectionField<T: FieldType>: Sized {
    fn project(slot: Option<&DisclosedField>, name: &'static str) -> Result<Self, Error>;
}

impl<T: FieldType> ProjectionField<T> for T {
    fn project(slot: Option<&DisclosedField>, name: &'static str) -> Result<Self, Error> {
        match slot {
            None => T::read_slot(None, name),
            Some(DisclosedField::Value(value)) => T::read_slot(Some(value), name),
            Some(_) => Err(Error::Withheld { field: name }),
        }
    }
}

impl<T: FieldType> ProjectionField<T> for Disclosed<T> {
    fn project(slot: Option<&DisclosedField>, name: &'static str) -> Result<Self, Error> {
        disclosed_slot(slot, name)
    }
}

use super::entity::WorthEntity;
use crate::Error;

/// A projection of entity [`RowSelection::Of`]: each field is the
/// entity's field of the same name, typed as T or Disclosed<T>, checked when it compiles.
// v2-guard: law-trait
pub trait RowSelection: Sized + 'static {
    type Of: WorthEntity;

    /// The projected fields' positions in the entity's declared fields, in
    /// the projection's own order.
    const FIELDS: &'static [usize];

    /// The projection of `slots`, one per projected field in order.
    fn from_slots(slots: &[Option<DisclosedField>]) -> Result<Self, Error>;
}

/// Proof that sorting a selection can use the projected value without a second fetch.
// v2-guard: law-trait
pub trait SelectedField<T, I>: RowSelection {
    fn selected(&self, field: crate::row::FieldRef<Self::Of, T, I>) -> &T;
}

// v2-guard: law-trait
pub trait SelectAt<T, S>: RowSelection {
    fn selected_at(&self) -> &T;
}

impl<M, T, I: crate::row::FieldMarker> SelectedField<T, I> for M
where
    M: SelectAt<T, I::Slot>,
{
    fn selected(&self, _: crate::row::FieldRef<Self::Of, T, I>) -> &T {
        self.selected_at()
    }
}
