//! Short borrows of one draft. A cursor retains only the row identity and
//! shared transaction reference, never a read guard across a subsequent write.
use super::{rows::Settable, Draft};
use crate::{Error, QueryPage};
use std::cell::RefCell;
use worth_query_decl::{
    lowering::{
        Declares, Entity, FieldRef, FieldType, InsertRow, PageSpec, ProgramScope, Query,
        WorthEntity, Writes,
    },
    EntityRef,
};

/// Shared transaction handle for a declared action.
pub struct Tx<'a, P: ProgramScope, A>(pub(super) RefCell<Draft<'a, P, A>>);

/// A copyable row address tied to one action attempt.
pub struct RowCursor<'t, 'a, P: ProgramScope, A, E> {
    tx: &'t Tx<'a, P, A>,
    id: EntityRef<E>,
}
impl<P: ProgramScope, A, E> Copy for RowCursor<'_, '_, P, A, E> {}
impl<P: ProgramScope, A, E> Clone for RowCursor<'_, '_, P, A, E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, P: ProgramScope, A> Tx<'a, P, A> {
    fn draft(&self) -> Result<std::cell::RefMut<'_, Draft<'a, P, A>>, Error> {
        self.0
            .try_borrow_mut()
            .map_err(|_| Error::unsupported("transaction", "a nested write is already active"))
    }
    /// Ask a declared supplier on the parent of this attempt.
    pub fn ask<Q: super::SuppliedQuestion<P, A>>(
        &self,
        input: Q::Request,
    ) -> Result<Q::Receipt, Q::Refusal> {
        self.draft()?.ask::<Q>(input)
    }
    /// Address a row without retaining a borrow of its fields.
    pub fn row<E: WorthEntity>(&self, id: EntityRef<E>) -> RowCursor<'_, 'a, P, A, E>
    where
        P: Declares<Entity, E>,
    {
        RowCursor { tx: self, id }
    }
    /// Insert using the entity's declared key, placement and initial values.
    pub fn insert<R: InsertRow<Entity: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>>(
        &self,
        row: R,
    ) -> Result<EntityRef<R::Entity>, Error>
    where
        P: Declares<Entity, R::Entity>,
        A: Writes<R::Entity>,
    {
        self.draft()?.insert(row)
    }
    /// Materialize the page before releasing the draft to the next write.
    pub fn query<Q: PageSpec>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.draft()?.query(query)
    }
    /// Read this attempt's current value.
    pub fn read_field<E: WorthEntity, T: FieldType, I>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<T>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.draft()?.read_field(id, field)
    }
    /// Set a single declared slot.
    pub fn set<E: WorthEntity, T: FieldType>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, T, impl Settable<E, A>>,
        value: T,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
    {
        self.draft()?.set(id, field, value)
    }
    /// Delete a row under whole-row authority.
    pub fn delete<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
        &self,
        id: EntityRef<E>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.draft()?.delete(id)
    }
}

impl<P: ProgramScope + Declares<Entity, E>, A, E: WorthEntity> RowCursor<'_, '_, P, A, E> {
    /// Read the slot as of this call.
    pub fn get<T: FieldType, I>(self, field: FieldRef<E, T, I>) -> Result<Option<T>, Error>
where {
        self.tx.read_field(self.id, field)
    }
    /// Update this row without invalidating other cursors.
    pub fn set<T: FieldType>(
        self,
        field: FieldRef<E, T, impl Settable<E, A>>,
        value: T,
    ) -> Result<(), Error> {
        self.tx.set(self.id, field, value)
    }
}
