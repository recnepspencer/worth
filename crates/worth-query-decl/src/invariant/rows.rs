//! Rows as a rule check reads them.

use worth_id::{EntityId, ScopeKey};
use worth_value::Value;

use super::attempt::Attempt;
use super::follow::{Follow, FollowDecl};
use crate::field::FieldType;
use crate::{EntityRef, Error, FieldRef, WorthEntity};

/// One stored row, as the platform hands it to a rule check: its identity,
/// its disclosure scope, one slot per declared field, for each path the
/// rule follows the rows it reaches at the path's end and, when requested, how
/// it stood before the movement, or that the movement deleted it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredRow {
    entity: EntityId,
    scope: ScopeKey,
    values: Vec<Option<Value>>,
    neighbors: Vec<Vec<StoredRow>>,
    prior: Prior,
    deleted: bool,
}

/// How a row a rule reads stood on the head before the movement it
/// decides.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Prior {
    /// Not requested by this scope.
    Unread,
    /// The movement left the row as it was.
    Unchanged,
    /// The row did not stand before: the movement created it.
    Absent,
    /// The row as it stood, one slot per declared field.
    Stood(Box<StoredRow>),
}

impl StoredRow {
    pub fn new(entity: EntityId, scope: ScopeKey, values: Vec<Option<Value>>) -> Self {
        Self {
            entity,
            scope,
            values,
            neighbors: Vec::new(),
            prior: Prior::Unread,
            deleted: false,
        }
    }

    /// A row a movement deleted, as a rule's changed-rows scope hands it:
    /// no values after the movement, and `stood`, how it stood before.
    pub fn deleted(stood: StoredRow) -> Self {
        Self {
            entity: stood.entity,
            scope: stood.scope,
            values: Vec::new(),
            neighbors: Vec::new(),
            prior: Prior::Stood(Box::new(stood)),
            deleted: true,
        }
    }

    /// Whether the movement deleted the row: it then holds no values,
    /// only how it stood ([`Prior::Stood`]).
    pub fn is_deleted(&self) -> bool {
        self.deleted
    }

    /// The row with what it reaches: one list per followed path, in the
    /// order the rule lists them.
    #[must_use]
    pub fn with_neighbors(self, neighbors: Vec<Vec<StoredRow>>) -> Self {
        Self { neighbors, ..self }
    }

    /// The row with how it stood before the movement a rule decides.
    #[must_use]
    pub fn with_prior(self, prior: Prior) -> Self {
        Self { prior, ..self }
    }

    pub fn prior(&self) -> &Prior {
        &self.prior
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
    /// The rows it reaches are public projections, not whole rows.
    projecting: bool,
    attempt: &'a Attempt<'a>,
}

impl<'a, E: WorthEntity> Row<'a, E> {
    pub fn id(&self) -> EntityRef<E> {
        EntityRef::admitted(self.row.entity)
    }

    pub fn scope_key(&self) -> ScopeKey {
        self.row.scope
    }

    /// Whether the row stands after the movement: `false` only for a row
    /// a rule's [`Scope::changed`](crate::Scope::changed) reads because
    /// the movement deleted it, which holds no value but
    /// [`before`](Self::before).
    pub fn exists(&self) -> bool {
        !self.row.deleted
    }

    /// The whole row as its declared type; refused for a deleted row.
    pub fn decode(&self) -> Result<E, Error> {
        self.standing()?;
        E::from_slots(&self.row.values)
    }

    /// The value of `field`, decoded as its declared type; refused for a
    /// deleted row, so a rule that never asks [`exists`](Self::exists)
    /// refuses a deletion rather than judge it as some other change.
    pub fn get<T: FieldType, const I: u16>(&self, field: FieldRef<E, T, I>) -> Result<T, Error> {
        self.standing()?;
        let slot = self.row.values.get(field.index()).and_then(Option::as_ref);
        T::read_slot(slot, field.name()).map_err(|error| error.for_field(field.name()))
    }

    fn standing(&self) -> Result<(), Error> {
        match self.row.deleted {
            false => Ok(()),
            true => Err(Error::invalid(
                E::ROW_NAME,
                "the movement deleted this row, which holds no value after it; ask `exists()` and read how it stood with `before()`",
            )),
        }
    }

    /// How the row stood, deleted since or not; none for a new row. The
    /// rows it follows are read only as they stand after the movement.
    pub fn before(&self) -> Result<Option<Row<'a, E>>, Error> {
        match &self.row.prior {
            Prior::Unread => Err(Error::invalid(
                E::ROW_NAME,
                "an invariant needs Scope::changed() to read prior values",
            )),
            Prior::Unchanged => Ok(Some(Row {
                row: self.row,
                follows: &[],
                projecting: self.projecting,
                attempt: self.attempt,
            })),
            Prior::Absent => Ok(None),
            Prior::Stood(row) => Ok(Some(Row {
                row,
                follows: &[],
                projecting: self.projecting,
                attempt: self.attempt,
            })),
        }
    }

    /// The rows the rule reaches at the end of `path`, as rows of `N`;
    /// refused, closed, unless the rule follows exactly that path into `N`
    /// itself: a path of the same relations reaching another entity never
    /// reads the rows the rule's follow admitted. What a gate reaches is
    /// read only as `projected`.
    pub(super) fn followed<N: WorthEntity>(
        &self,
        path: FollowDecl,
        projected: bool,
    ) -> Result<ScopeRows<'a, N>, Error> {
        if self.projecting != projected {
            return Err(Error::invalid(
                E::ROW_NAME,
                "a gate reads the public projections of the rows it follows, with `Row::projected`; an invariant reads them whole, with `Row::reached`",
            ));
        }
        let into_n = path
            .hops()
            .last()
            .is_some_and(|end| *end.reaches() == N::ENTITY);
        let at = (self.follows.iter()).position(|follow| into_n && follow.decl() == path);
        let rows = at.and_then(|at| self.row.neighbors.get(at)).ok_or_else(|| {
            let hops: Vec<String> = (path.hops())
                .map(|hop| format!("`{}` {:?}", hop.relation(), hop.direction()))
                .collect();
            Error::invalid(
                E::ROW_NAME,
                format!("a rule reads relation {} without following it; list the path in its `FOLLOWS`", hops.join(", then ")),
            )
        })?;
        Ok(ScopeRows {
            rows,
            follows: &[],
            projecting: false,
            attempt: self.attempt,
        })
    }
}

/// The rows of `E` in one rule scope, each read once; or the rows one row
/// reaches at the end of a followed path, read as following nothing.
pub struct ScopeRows<'a, E> {
    pub(super) attempt: &'a Attempt<'a>,
    rows: &'a [StoredRow],
    follows: &'a [Follow<E>],
    projecting: bool,
}

impl<'a, E: WorthEntity> ScopeRows<'a, E> {
    /// Admits `rows` as rows of `E` following `follows`: each from `E`'s
    /// table with one slot per declared field, as it stood before too when
    /// it carries that, and one list of reached rows per followed path,
    /// each from the path's end table at its arity: the rows a path
    /// reaches are its end rows alone, whatever its length.
    pub(super) fn admit(
        rows: &'a [StoredRow],
        follows: &'a [Follow<E>],
        attempt: &'a Attempt<'a>,
    ) -> Result<Self, Error> {
        let mismatch = |field: &str, reason| {
            Error::Value(worth_value::Error::SchemaMismatch {
                field: field.to_owned(),
                reason,
            })
        };
        for row in rows {
            EntityRef::<E>::new(row.entity)?;
            let before = match &row.prior {
                Prior::Stood(before) => Some(before),
                Prior::Unread | Prior::Unchanged | Prior::Absent => None,
            };
            // A deleted row holds no value after the movement, only how it
            // stood; a row as it stood is never itself deleted.
            let arity = |row: &StoredRow| row.values.len() == E::FIELDS.len() && !row.deleted;
            let after = match row.deleted {
                true => row.values.is_empty() && before.is_some(),
                false => arity(row),
            };
            if !after || before.is_some_and(|before| before.entity != row.entity || !arity(before))
            {
                return Err(mismatch(
                    E::ROW_NAME,
                    "row arity differs from the entity's field count",
                ));
            }
            if row.neighbors.len() != follows.len() {
                return Err(mismatch(
                    E::ROW_NAME,
                    "a row carries one list of reached rows per followed path",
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
                            decl.neighbor(),
                            "a reached row is a row of the path's end entity, at its arity, carrying no rows of its own",
                        ));
                    }
                }
            }
        }
        Ok(Self {
            rows,
            follows,
            projecting: false,
            attempt,
        })
    }

    /// The same rows as a gate reads them: every row they reach shows its
    /// public projections alone.
    pub(super) fn projecting(self) -> Self {
        Self {
            projecting: true,
            ..self
        }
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
        let (follows, projecting, attempt) = (self.follows, self.projecting, self.attempt);
        self.rows.iter().map(move |row| Row {
            row,
            follows,
            projecting,
            attempt,
        })
    }
}
