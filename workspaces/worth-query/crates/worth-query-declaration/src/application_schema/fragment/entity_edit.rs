//! Typed partial record changes, encoded before any candidate effect is retained.
use super::{
    ColumnIdentity, OptionalRecordEdit, RecordRefusal, RecordRefusalKind, RecordSelection,
};
use crate::application_schema::{ApplicationScalarValueBinding, ApplicationValue};
use std::{collections::BTreeMap, marker::PhantomData};

/// A requested change to a scalar column. Only an optional column can be cleared.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FieldEdit<T> {
    #[default]
    Keep,
    Set(T),
    Clear,
}

/// A partial edit of one aspect, scoped to its fragment and entity.
/// Repeated edits to the same column use the last change. Keep leaves prior
/// requests untouched.
pub struct EntityEdit<F, E, A> {
    changes: BTreeMap<&'static str, (ColumnIdentity, Option<ApplicationValue>)>,
    pub(super) records: BTreeMap<&'static str, OptionalRecordEdit>,
    member: PhantomData<fn() -> (F, E, A)>,
}

impl<F, E, A> Default for EntityEdit<F, E, A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<F, E, A> EntityEdit<F, E, A> {
    pub const fn new() -> Self {
        Self {
            changes: BTreeMap::new(),
            records: BTreeMap::new(),
            member: PhantomData,
        }
    }

    pub fn field<S: RecordSelection<Fragment = F, Entity = E, Aspect = A>>(
        mut self,
        selection: S,
        change: FieldEdit<S::Value>,
    ) -> Result<Self, RecordRefusal> {
        let value = match change {
            FieldEdit::Keep => return Ok(self),
            FieldEdit::Set(value) => {
                S::Binding::validate(&value).map_err(|cause| {
                    RecordRefusal::new(selection.field(), RecordRefusalKind::Encode(cause.into()))
                })?;
                Some(S::Binding::encode(&value).map_err(|cause| {
                    RecordRefusal::new(selection.field(), RecordRefusalKind::Encode(cause))
                })?)
            }
            FieldEdit::Clear => None,
        };
        let identity = selection.identity();
        self.changes.insert(identity.field(), (identity, value));
        Ok(self)
    }

    #[doc(hidden)]
    pub fn into_changes(
        self,
    ) -> (
        impl Iterator<Item = (ColumnIdentity, Option<ApplicationValue>)>,
        impl Iterator<Item = OptionalRecordEdit>,
    ) {
        (self.changes.into_values(), self.records.into_values())
    }
}
