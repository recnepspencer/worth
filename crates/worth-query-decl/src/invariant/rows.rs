//! Rows as a rule check reads them.

use worth_id::{EntityId, ScopeKey};
use worth_value::Value;

use super::follow::{Follow, FollowDirection};
use crate::field::FieldType;
use crate::{EntityRef, Error, FieldRef, WorthEntity};

/// One stored row, as the platform hands it to a rule check: its identity,
/// its disclosure scope, one slot per declared field and, for each
/// relation the rule follows, the neighbour rows it reaches there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredRow {
    entity: EntityId,
    scope: ScopeKey,
    values: Vec<Option<Value>>,
    neighbors: Vec<Vec<StoredRow>>,
}

impl StoredRow {
    pub fn new(entity: EntityId, scope: ScopeKey, values: Vec<Option<Value>>) -> Self {
        Self {
            entity,
            scope,
            values,
            neighbors: Vec::new(),
        }
    }

    /// The row with its neighbours: one list per followed relation, in the
    /// order the rule lists them.
    #[must_use]
    pub fn with_neighbors(self, neighbors: Vec<Vec<StoredRow>>) -> Self {
        Self { neighbors, ..self }
    }

    pub fn neighbors(&self) -> &[Vec<StoredRow>] {
        &self.neighbors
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
    follows: &'a [Follow<E>],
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
    pub fn get<T: FieldType, const I: u16>(&self, field: FieldRef<E, T, I>) -> Result<T, Error> {
        let slot = self.row.values.get(field.index()).and_then(Option::as_ref);
        T::read_slot(slot, field.name()).map_err(|error| error.for_field(field.name()))
    }

    /// The neighbours the rule follows `relation` to in `direction`, as
    /// rows of `N`; refused, closed, unless the rule follows it so into
    /// `N` itself: a relation of the same name reaching another entity
    /// never reads the rows the rule's follow admitted.
    pub(super) fn followed<N: WorthEntity>(
        &self,
        relation: &'static str,
        direction: FollowDirection,
    ) -> Result<ScopeRows<'a, N>, Error> {
        let at = (self.follows.iter()).position(|follow| {
            let decl = follow.decl();
            decl.relation() == relation
                && decl.direction() == direction
                && decl.neighbor() == N::NAME
                && decl.neighbor_table() == N::ENTITY.table()
                && decl.neighbor_fields() == N::FIELDS.len()
        });
        let rows = at.and_then(|at| self.row.neighbors.get(at)).ok_or_else(|| {
            Error::invalid(
                E::NAME,
                format!("a rule reads relation `{relation}` {direction:?} without following it; list it in `WorthInvariant::FOLLOWS`"),
            )
        })?;
        Ok(ScopeRows { rows, follows: &[] })
    }
}

/// The rows of `E` in one rule scope, each read once; or the neighbours
/// one row reaches along a followed relation, which follow nothing.
pub struct ScopeRows<'a, E> {
    rows: &'a [StoredRow],
    follows: &'a [Follow<E>],
}

impl<'a, E: WorthEntity> ScopeRows<'a, E> {
    /// Admits `rows` as rows of `E` following `follows`: each from `E`'s
    /// table with one slot per declared field, and one neighbour list per
    /// follow, each neighbour from its table with its own arity and no
    /// neighbours of its own.
    pub(crate) fn admit(rows: &'a [StoredRow], follows: &'a [Follow<E>]) -> Result<Self, Error> {
        let mismatch = |field: &str, reason| {
            Error::Value(worth_value::Error::SchemaMismatch {
                field: field.to_owned(),
                reason,
            })
        };
        for row in rows {
            EntityRef::<E>::new(row.entity)?;
            if row.values.len() != E::FIELDS.len() {
                return Err(mismatch(
                    E::NAME,
                    "row arity differs from the entity's field count",
                ));
            }
            if row.neighbors.len() != follows.len() {
                return Err(mismatch(
                    E::NAME,
                    "a row carries one neighbour list per followed relation",
                ));
            }
            for (follow, reached) in follows.iter().zip(&row.neighbors) {
                let decl = follow.decl();
                for neighbor in reached {
                    if neighbor.entity.table() != decl.neighbor_table()
                        || neighbor.values.len() != decl.neighbor_fields()
                        || !neighbor.neighbors.is_empty()
                    {
                        return Err(mismatch(
                            decl.relation(),
                            "a neighbour is a row of the followed entity, at its arity, following nothing",
                        ));
                    }
                }
            }
        }
        Ok(Self { rows, follows })
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Whether `test` holds for some row, stopping at the first that
    /// passes or fails to read.
    pub fn any(
        &self,
        mut test: impl FnMut(Row<'a, E>) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        for row in self.iter() {
            if test(row)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = Row<'a, E>> + 'a {
        let follows = self.follows;
        self.rows.iter().map(move |row| Row { row, follows })
    }
}
