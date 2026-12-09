//! Rows as a rule check reads them.

use std::marker::PhantomData;

use worth_id::{EntityId, ScopeKey};
use worth_value::Value;

use crate::field::FieldType;
use crate::{EntityRef, Error, FieldRef, WorthEntity};

/// One stored row, as the platform hands it to a rule check: its identity,
/// its disclosure scope and one slot per declared field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredRow {
    entity: EntityId,
    scope: ScopeKey,
    values: Vec<Option<Value>>,
}

impl StoredRow {
    pub fn new(entity: EntityId, scope: ScopeKey, values: Vec<Option<Value>>) -> Self {
        Self {
            entity,
            scope,
            values,
        }
    }

    pub fn entity(&self) -> EntityId {
        self.entity
    }

    pub fn scope_key(&self) -> ScopeKey {
        self.scope
    }

    pub fn values(&self) -> &[Option<Value>] {
        &self.values
    }
}

/// A typed view of one row of `E`.
pub struct Row<'a, E> {
    row: &'a StoredRow,
    entity: PhantomData<fn() -> E>,
}

impl<'a, E: WorthEntity> Row<'a, E> {
    pub fn id(&self) -> EntityRef<E> {
        EntityRef::admitted(self.row.entity)
    }

    pub fn scope_key(&self) -> ScopeKey {
        self.row.scope
    }

    /// The whole row as its declared type.
    pub fn decode(&self) -> Result<E, Error> {
        E::from_slots(&self.row.values)
    }

    /// The value of `field`, decoded as its declared type.
    pub fn get<T: FieldType>(&self, field: FieldRef<E, T>) -> Result<T, Error> {
        let slot = self.row.values.get(field.index()).and_then(Option::as_ref);
        T::read_slot(slot, field.name()).map_err(|error| error.for_field(field.name()))
    }
}

/// The rows of `E` in one rule scope, each read once.
pub struct ScopeRows<'a, E> {
    rows: &'a [StoredRow],
    entity: PhantomData<fn() -> E>,
}

impl<'a, E: WorthEntity> ScopeRows<'a, E> {
    /// Admits `rows` as rows of `E`: each from `E`'s table with one slot per
    /// declared field.
    pub(crate) fn admit(rows: &'a [StoredRow]) -> Result<Self, Error> {
        for row in rows {
            EntityRef::<E>::new(row.entity)?;
            if row.values.len() != E::FIELDS.len() {
                return Err(Error::Value(worth_value::Error::SchemaMismatch {
                    field: E::NAME.to_owned(),
                    reason: "row arity differs from the entity's field count",
                }));
            }
        }
        Ok(Self {
            rows,
            entity: PhantomData,
        })
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = Row<'a, E>> + 'a {
        self.rows.iter().map(|row| Row {
            row,
            entity: PhantomData,
        })
    }
}
