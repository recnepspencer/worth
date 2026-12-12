//! What a rule check reads: a scope chosen from the changed key alone.

use std::marker::PhantomData;

use worth_id::{EntityId, ScopeKey};

use crate::field::FieldType;
use crate::{EntityRef, Error, FieldRef, WorthEntity, WorthOwned};

/// The rows one rule check reads, as the platform loads them.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ScopeSelect {
    /// One row.
    Row(EntityId),
    /// Every owned child of one parent.
    ChildrenOf(EntityId),
    /// Every row of one disclosure scope.
    Partition(ScopeKey),
    /// Every row of the table.
    Table,
    /// The rows of the table a gated movement changed that stand after
    /// it, read without scanning the rest: a gate's incremental scope.
    Changed,
}

/// A typed rule scope over rows of `E`.
pub struct Scope<E> {
    select: ScopeSelect,
    entity: PhantomData<fn() -> E>,
}

impl<E: WorthEntity> Scope<E> {
    pub fn row(row: EntityRef<E>) -> Self {
        Self::from_select(ScopeSelect::Row(row.id()))
    }

    pub fn partition(scope: ScopeKey) -> Self {
        Self::from_select(ScopeSelect::Partition(scope))
    }

    pub fn table() -> Self {
        Self::from_select(ScopeSelect::Table)
    }

    /// The rows of `E` the movement a [`WorthGate`](crate::WorthGate)
    /// decides changed (created, edited or moved), each with how it stood
    /// before; rows it left alone are never read. An invariant chooses
    /// the scope each changed key reaches instead: the spine refuses this
    /// one from it.
    pub fn changed() -> Self {
        Self::from_select(ScopeSelect::Changed)
    }

    pub fn select(&self) -> ScopeSelect {
        self.select
    }

    /// Admits a scope a loader hands back: a row of `E`'s table, or the
    /// children of a row of `E`'s owner.
    pub(crate) fn admit(select: ScopeSelect) -> Result<Self, Error> {
        match select {
            ScopeSelect::Row(row) => {
                EntityRef::<E>::new(row)?;
            }
            ScopeSelect::ChildrenOf(parent) => {
                let owned = E::ENTITY.owner();
                if !owned.is_some_and(|owner| parent.table() == owner.table()) {
                    return Err(Error::invalid(
                        E::ROW_NAME,
                        "a children scope names a row of the entity's owner",
                    ));
                }
            }
            ScopeSelect::Partition(_) | ScopeSelect::Table | ScopeSelect::Changed => {}
        }
        Ok(Self::from_select(select))
    }

    fn from_select(select: ScopeSelect) -> Self {
        Self {
            select,
            entity: PhantomData,
        }
    }
}

impl<E: WorthOwned> Scope<E> {
    /// Every child of `parent`: the scope of a rule over siblings.
    pub fn children_of(parent: EntityRef<E::Parent>) -> Self {
        Self::from_select(ScopeSelect::ChildrenOf(parent.id()))
    }
}

/// A key the candidate changed: the row, its disclosure scope and, for an
/// owned row, its parent. It carries no field values.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct KeyChange {
    entity: EntityId,
    scope: ScopeKey,
    parent: Option<EntityId>,
}

impl KeyChange {
    pub fn new(entity: EntityId, scope: ScopeKey) -> Self {
        Self {
            entity,
            scope,
            parent: None,
        }
    }

    #[must_use]
    pub fn with_parent(self, parent: EntityId) -> Self {
        Self {
            parent: Some(parent),
            ..self
        }
    }
}

/// The changed key as `prepare_scope` sees it. There is no row behind it:
/// a scope is chosen from keys alone, and rows are read once, in `check`.
pub struct ChangedKey<'a, E> {
    change: &'a KeyChange,
    entity: PhantomData<fn() -> E>,
}

impl<'a, E: WorthEntity> ChangedKey<'a, E> {
    /// Admits `change` as a key of `E`, with a parent of `E`'s declared
    /// owner exactly when `E` is owned.
    pub(crate) fn admit(change: &'a KeyChange) -> Result<Self, Error> {
        EntityRef::<E>::new(change.entity)?;
        match (E::ENTITY.owner(), change.parent) {
            (None, None) => {}
            (Some(owner), Some(parent)) if parent.table() == owner.table() => {}
            _ => {
                return Err(Error::invalid(
                    E::ROW_NAME,
                    "a changed key carries a parent exactly when the entity is owned, and the parent is a row of the owner",
                ))
            }
        }
        Ok(Self {
            change,
            entity: PhantomData,
        })
    }

    pub fn entity(&self) -> EntityRef<E> {
        EntityRef::admitted(self.change.entity)
    }

    pub fn scope_key(&self) -> ScopeKey {
        self.change.scope
    }

    /// Never callable: it exists so that reading a field in `prepare_scope`
    /// names the fix instead of failing as an unknown method.
    pub fn get<T: FieldType, const I: u16>(&self, field: FieldRef<E, T, I>) -> Result<T, Error>
    where
        Self: RowsAreReadInCheck,
    {
        self.unreadable(field.index())
    }
}

impl<E: WorthOwned> ChangedKey<'_, E> {
    pub fn parent(&self) -> EntityRef<E::Parent> {
        // `admit` checked that an owned key carries a parent of the owner.
        let parent = self.change.parent.unwrap_or(self.change.entity);
        EntityRef::admitted(parent)
    }
}

/// Implemented by nothing: `prepare_scope` has no row to read.
#[diagnostic::on_unimplemented(
    message = "`WorthInvariant::prepare_scope` cannot read rows",
    label = "prepare_scope sees only the changed key",
    note = "choose the scope from `changed.entity()`, `changed.parent()` or `changed.scope_key()`, then read rows once in `WorthInvariant::check`"
)]
// v2-guard: law-trait
pub trait RowsAreReadInCheck: sealed::Sealed {
    fn unreadable<T>(&self, field: usize) -> Result<T, Error>;
}

mod sealed {
    /// Implemented by nothing, so no crate can make `prepare_scope` read.
    // v2-guard: law-trait
    pub trait Sealed {}
}
