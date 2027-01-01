//! The common disclosed reads shared by `PinnedSnapshot`, `PreviewSnapshot`,
//! and `Confined`. A sealed borrow prevents a generic reader from extracting
//! a cloneable pin out of a borrowed preview or confined recipe.
use std::num::NonZeroUsize;

use worth_id::{EntityId, Stamp};
use worth_query_decl::lowering::{
    disclosed_slot, AllOpen, BlobSlot, CheckVerdict, ComponentRef, Declares, Disclosed, Entity,
    FieldRef, FieldType, Index, Naming, Producer, Query, Record, Reduced, Reduction, ReductionKey,
    Relation, SettledProducer, SplitsWith, SubjectRef, WorthAspect, WorthCheck, WorthComponents,
    WorthEntity, WorthIndex, WorthNameDiscriminator, WorthQuery, WorthReduction, WorthRelation,
    WorthRow,
};
use worth_query_decl::{EntityRef, FormulaField};
use worth_relational::{EdgeDirection, EntityName, NameSelection, ResolvedName};
use worth_store::BlobReader;

use crate::disclose::DisclosedEntity;
use crate::query::{Cursor, QueryPage, Ranked, Window};
use crate::Error;

mod neighborhood;
mod source;
use super::Walk;
use neighborhood::neighborhood;

/// Paging and slice options for [`SnapshotRead::query_with`].
#[derive(Clone, Copy, Debug, Default)]
pub enum QueryOptions<'a> {
    /// First page in declared order with the query's default limit.
    #[default]
    First,
    /// Continue after an authenticated cursor with the default limit.
    After(&'a Cursor),
    /// A smaller page capped at the query's page size.
    Page {
        after: Option<&'a Cursor>,
        limit: NonZeroUsize,
    },
    /// All disclosed matches in query order under one release fence.
    All,
}

/// Disclosed reads common to a published pin, a borrowed settled preview,
/// and a confined recipe.
// v2-guard: law-trait
pub trait SnapshotRead<P>: source::Source<P> {
    /// Read a followed field and its complete disclosed lineage at this snapshot.
    fn followed<E, T: worth_query_decl::lowering::EmittedEntity, const I: u16>(
        &self,
        row: EntityRef<E>,
        field: FieldRef<E, worth_query_decl::Ref<T>, I>,
    ) -> Result<super::Followed<EntityRef<T>>, Error>
    where
        E: worth_query_decl::lowering::Follows<I>,
        P: Declares<Entity, E> + Declares<Entity, T>,
    {
        use super::{Followed, Picked};
        let picked = match self.door() {
            source::Door::Pin(pin) => pin.picked(row, field),
            source::Door::Confined(c) => c.picked(row, field),
        }?;
        Ok(match picked {
            Picked::Holder(id) => Followed::Live(id),
            Picked::Choose(mut candidates) => {
                candidates.sort_unstable();
                Followed::Broken { candidates }
            }
            Picked::Gone => Followed::Retired,
            Picked::Cleared | Picked::Withheld => Followed::Withheld,
        })
    }

    fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        match self.door() {
            source::Door::Pin(pin) => pin.name_of(entity),
            source::Door::Confined(c) => c.name_of(entity),
        }
    }

    fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        match self.door() {
            source::Door::Pin(pin) => pin.resolve_stored_name(name.id(), selection),
            source::Door::Confined(c) => c.resolve_stored_name(name.id().to_bytes(), selection),
        }
    }

    fn resolve_side<S, D>(
        &self,
        name: EntityName,
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, Error>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.resolve_stored_side::<S, D>(name.id(), role, side),
            source::Door::Confined(c) => c.resolve_side::<S, D>(name.id().to_bytes(), role, side),
        }
    }

    /// Read an open row. Hidden and absent rows both return None.
    fn get_row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.get_row::<E>(id),
            source::Door::Confined(c) => c.get_row::<E>(id),
        }
    }

    /// Read an open row, returning a not-found error if it is absent or hidden.
    fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<Entity, E>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.row::<E>(id),
            source::Door::Confined(c) => c.row::<E>(id),
        }
    }

    /// Read the row with each field disclosed according to the reader's authority.
    fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.view::<E>(id),
            source::Door::Confined(c) => c.view::<E>(id),
        }
    }

    /// Hidden and absent rows both return None.
    fn get_view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<E::View>, Error>
    where
        P: Declares<Entity, E>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.get_view(id),
            source::Door::Confined(c) => c.get_view::<E>(id),
        }
    }

    /// An invisible row discloses every field as absent.
    fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Disclosed<T>, Error>
    where
        P: Declares<Entity, E>,
    {
        match self.door() {
            source::Door::Pin(pin) => {
                let slot = pin.disclosed_field(id, field.index())?;
                Ok(disclosed_slot(slot.as_ref(), field.name())?)
            }
            source::Door::Confined(c) => c.field::<E, T, I>(id, field),
        }
    }
    fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<Entity, E>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.exists::<E>(id),
            source::Door::Confined(c) => c.exists::<E>(id),
        }
    }
    fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error>
    where
        P: Declares<Entity, E>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.stamp::<E>(id),
            source::Door::Confined(c) => Err(c.outside(E::ROW_NAME)),
        }
    }
    fn aspect<R: WorthAspect>(
        &self,
        entity: EntityRef<R::Of>,
    ) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<Record, R>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.aspect::<R>(entity),
            source::Door::Confined(c) => Err(c.outside(R::ROW_NAME)),
        }
    }
    /// Resolve a mobile member's disclosed component.
    fn component_of<C: WorthComponents>(
        &self,
        member: EntityRef<C::Member>,
    ) -> Result<Option<ComponentRef<C>>, Error>
    where
        P: Declares<Entity, C::Member>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.component_of::<C>(member),
            source::Door::Confined(c) => c.component_of::<C>(member),
        }
    }

    /// Evaluated formula value for `field` of row `id`.
    fn formula_value<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, FormulaField<T>, I>,
    ) -> Result<Disclosed<T>, Error>
    where
        P: Declares<Entity, E>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.formula_value::<E, T, I>(id, field),
            source::Door::Confined(c) => Err(c.outside(E::ROW_NAME)),
        }
    }
    /// Fold a declared group in its total order. Missing field or owner
    /// rights withhold even the distinction between empty and occupied.
    fn reduction<R: WorthReduction>(
        &self,
        at: impl ReductionKey<R::Group>,
    ) -> Result<Reduced<R::Summary>, Error>
    where
        P: Declares<Reduction, R>,
    {
        let group = at.into_group_ref();
        match self.door() {
            source::Door::Pin(pin) => pin.reduction::<R>(&group),
            source::Door::Confined(c) => c.reduction::<R>(&group),
        }
    }

    fn output<W: SettledProducer>(
        &self,
        subject: impl SubjectRef<P, Subject = W::Subject>,
    ) -> Result<Option<W::Output>, Error>
    where
        P: Declares<Producer, W>,
    {
        match self.door() {
            source::Door::Pin(pin) => {
                let (id, group) = subject.subject()?;
                pin.output::<W>(id, group, |_| {})
            }
            source::Door::Confined(c) => c.output::<P, W>(subject),
        }
    }
    fn check<W: WorthCheck>(
        &self,
        subject: impl SubjectRef<P, Subject = W::Subject>,
    ) -> Result<CheckVerdict, Error>
    where
        P: Declares<Producer, W>,
    {
        super::PinnedCore::verdict::<W>(self.output::<W>(subject))
    }

    /// Read the first page in the declared order.
    fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.query_with(query, QueryOptions::First)
    }

    /// Read a query with explicit paging or full-result options.
    fn query_with<Q: WorthQuery>(
        &self,
        query: Q,
        options: QueryOptions<'_>,
    ) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        let (window, limit) = match options {
            QueryOptions::First => (Window::First, None),
            QueryOptions::After(cursor) => (Window::After(cursor), None),
            QueryOptions::Page { after, limit } => {
                (after.map_or(Window::First, Window::After), Some(limit))
            }
            QueryOptions::All => (Window::All, None),
        };
        match self.door() {
            source::Door::Pin(pin) => pin.run_query(query, window, limit),
            source::Door::Confined(c) => c.run_query(query, window, limit),
        }
    }

    fn search<I: WorthIndex<On: WorthEntity>>(
        &self,
        terms: &[&str],
        limit: usize,
    ) -> Result<Vec<Ranked<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.search::<I>(terms, limit),
            source::Door::Confined(c) => Err(c.outside(I::INDEX.name())),
        }
    }

    neighborhood!(neighbors, From, To, Out);
    neighborhood!(neighbors_in, To, From, In);

    /// Open the blob selected by the disclosed field on this snapshot.
    fn open_blob<E: WorthEntity + WorthRow, F: BlobSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Option<BlobReader>, Error>
    where
        P: Declares<Entity, E>,
    {
        match self.door() {
            source::Door::Pin(pin) => pin.open_blob::<E, F, I>(id, field),
            source::Door::Confined(c) => Err(c.outside(E::ROW_NAME)),
        }
    }
}
impl<P, S: source::Source<P>> SnapshotRead<P> for S {}
