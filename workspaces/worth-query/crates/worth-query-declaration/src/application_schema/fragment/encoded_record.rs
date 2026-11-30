//! A row encoded by its own codec before its installed definition is known.
use super::super::ApplicationValue;
use super::{Record, RecordRefusal, Shape};
use std::any::TypeId;
use std::collections::BTreeMap;

/// One row's columns, keyed relative to the row. Only
/// `AspectDefinition::admit_encoded` qualifies them for a stored aspect; it
/// also reports a refused encoding, under that aspect's path.
#[doc(hidden)]
pub struct EncodedRecord {
    pub(super) set: TypeId,
    pub(super) row: TypeId,
    pub(super) columns: Result<BTreeMap<String, ApplicationValue>, RecordRefusal>,
}

impl EncodedRecord {
    pub fn of<Set: Record<T>, T: 'static>(value: &T) -> Self {
        Self {
            set: TypeId::of::<Set>(),
            row: TypeId::of::<T>(),
            columns: Set::record().encode(value, ""),
        }
    }
}
