//! The common disclosed reads shared by `ReadHead`, `WorldRead`,
//! and `Reads`. A sealed borrow prevents a generic reader from extracting
//! a cloneable pin out of a borrowed preview or confined recipe.
use std::num::NonZeroUsize;

use worth_id::{EntityId, Stamp};
use worth_query_decl::lowering::{
    disclosed_slot, AllOpen, BlobSlot, CheckVerdict, ComponentRef, Declares, Disclosed, Entity,
    FieldRef, FieldType, Index, Naming, PageSpec, Producer, Query, Record, Reduction, ReductionKey,
    Relation, SettledProducer, SplitsWith, SubjectRef, Whole, WorthAspect, WorthCheck,
    WorthComponents, WorthEntity, WorthIndex, WorthNameDiscriminator, WorthReduction,
    WorthRelation, WorthRow,
};
use worth_query_decl::{EntityRef, FormulaField};
use worth_relational::{EdgeDirection, EntityName, NameSelection, ResolvedName};
use worth_store::BlobReader;

use crate::disclose::DisclosedEntity;
use crate::query::{Cursor, QueryPage, Ranked, Window};
use crate::Error;

mod neighborhood;
use super::answers::Recording;
use super::{PinnedCore, ReadHead, Reads, WorldRead};

enum Door<'a> {
    Pin(&'a PinnedCore),
    Reads(Recording<'a>),
}

impl<P> ReadHead<P> {
    fn door(&self) -> Door<'_> {
        Door::Pin(&self.inner)
    }
}
impl<P> WorldRead<'_, P> {
    fn door(&self) -> Door<'_> {
        Door::Pin(self.settled)
    }
}
impl<P, Qn> Reads<'_, P, Qn> {
    fn door(&self) -> Door<'_> {
        Door::Reads(self.inner)
    }
}

use super::Walk;
use neighborhood::neighborhood;

macro_rules! disclosed_reads {
    ($program:ident) => {
        /// Disclosed pair hits and undecided coverage from this snapshot.
        pub fn pairs<W: worth_query_decl::lowering::WorthPairProducer>(
            &self,
            query: crate::PairQuery<W>,
        ) -> Result<super::SettledPage<W::Row>, Error>
        where
            $program: Declares<worth_query_decl::lowering::PairProducer, W>,
        {
            match self.door() {
                Door::Pin(pin) => pin.paired::<W>(
                    &super::PairsOf::from_query::<W>(query)?,
                    &mut Default::default(),
                ),
                Door::Reads(c) => c.pairs::<W>(query),
            }
        }

        /// One hop of disclosed history, even after the selected row retired.
        pub fn lineage<T: worth_query_decl::lowering::EmittedEntity>(
            &self,
            selection: worth_query_decl::FollowRef<T>,
        ) -> Result<Option<crate::FollowLineage<T>>, Error>
        where
            $program: Declares<Entity, T>,
        {
            use worth_query_decl::lowering::EmittedNames;
            let worth_value::Value::Name(name) = selection.to_value()? else {
                return Err(Error::undeclared(T::ROW_NAME));
            };
            match self.door() {
                Door::Pin(pin) => pin.lineage(
                    *name,
                    pin.pinned()?
                        .core
                        .lowered
                        .typed_scheme::<EmittedNames<T>>()?,
                ),
                Door::Reads(c) => c.lineage::<T>(*name),
            }
        }

        /// Read a followed field and its complete disclosed lineage at this snapshot.
        pub fn followed<
            E,
            T: worth_query_decl::lowering::EmittedEntity,
            I: worth_query_decl::lowering::FieldMarker + 'static,
        >(
            &self,
            row: EntityRef<E>,
            field: FieldRef<E, worth_query_decl::FollowRef<T>, I>,
        ) -> Result<super::Followed<EntityRef<T>>, Error>
        where
            E: worth_query_decl::lowering::Follows<I>,
            $program: Declares<Entity, E> + Declares<Entity, T>,
        {
            let picked = match self.door() {
                Door::Pin(pin) => pin.picked(row, field),
                Door::Reads(c) => c.picked(row, field),
            }?;
            Ok(super::picks::followed(picked))
        }

        pub fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
            match self.door() {
                Door::Pin(pin) => pin.name_of(entity),
                Door::Reads(c) => c.name_of(entity),
            }
        }

        pub fn resolve_name(
            &self,
            name: EntityName,
            selection: NameSelection<'_>,
        ) -> Result<ResolvedName<EntityId>, Error> {
            match self.door() {
                Door::Pin(pin) => pin.resolve_stored_name(name.id(), selection),
                Door::Reads(c) => c.resolve_stored_name(name.id().to_bytes(), selection),
            }
        }

        pub fn resolve_side<S, D>(
            &self,
            name: EntityName,
            role: S::Role,
            side: &D,
        ) -> Result<ResolvedName<EntityId>, Error>
        where
            S: SplitsWith<D>,
            S::Target: WorthEntity,
            D: WorthNameDiscriminator<Role = S::Role>,
            $program: Declares<Naming, S> + Declares<Entity, S::Target>,
        {
            match self.door() {
                Door::Pin(pin) => pin.resolve_stored_side::<S, D>(name.id(), role, side),
                Door::Reads(c) => c.resolve_side::<S, D>(name.id().to_bytes(), role, side),
            }
        }

        /// Read an open row. Hidden and absent rows both return None.
        pub fn get_row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error>
        where
            $program: Declares<Entity, E>,
        {
            match self.door() {
                Door::Pin(pin) => pin.get_row::<E>(id),
                Door::Reads(c) => c.get_row::<E>(id),
            }
        }

        /// Read an open row, returning a not-found error if it is absent or hidden.
        pub fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
        where
            $program: Declares<Entity, E>,
        {
            match self.door() {
                Door::Pin(pin) => pin.row::<E>(id),
                Door::Reads(c) => c.row::<E>(id),
            }
        }

        /// Read the row with each field disclosed according to the reader's authority.
        pub fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
        where
            $program: Declares<Entity, E>,
        {
            match self.door() {
                Door::Pin(pin) => pin.view::<E>(id),
                Door::Reads(c) => c.view::<E>(id),
            }
        }

        /// Hidden and absent rows both return None.
        pub fn get_view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<E::View>, Error>
        where
            $program: Declares<Entity, E>,
        {
            match self.door() {
                Door::Pin(pin) => pin.get_view(id),
                Door::Reads(c) => c.get_view::<E>(id),
            }
        }

        /// An invisible row discloses every field as absent.
        pub fn field<E: WorthEntity, T: FieldType, I>(
            &self,
            id: EntityRef<E>,
            field: FieldRef<E, T, I>,
        ) -> Result<Disclosed<T>, Error>
        where
            $program: Declares<Entity, E>,
        {
            match self.door() {
                Door::Pin(pin) => {
                    let slot = pin.disclosed_field(id, field.index())?;
                    Ok(disclosed_slot(slot.as_ref(), field.name())?)
                }
                Door::Reads(c) => c.field::<E, T, I>(id, field),
            }
        }
        pub fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
        where
            $program: Declares<Entity, E>,
        {
            match self.door() {
                Door::Pin(pin) => pin.exists::<E>(id),
                Door::Reads(c) => c.exists::<E>(id),
            }
        }
        pub fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error>
        where
            $program: Declares<Entity, E>,
        {
            match self.door() {
                Door::Pin(pin) => pin.stamp::<E>(id),
                Door::Reads(c) => Err(c.outside(E::ROW_NAME)),
            }
        }
        pub fn aspect<R: WorthAspect>(
            &self,
            entity: EntityRef<R::Of>,
        ) -> Result<Option<DisclosedEntity<R>>, Error>
        where
            $program: Declares<Record, R>,
        {
            match self.door() {
                Door::Pin(pin) => pin.aspect::<R>(entity),
                Door::Reads(c) => Err(c.outside(R::ROW_NAME)),
            }
        }
        /// Resolve a mobile member's disclosed component.
        pub fn component_of<C: WorthComponents>(
            &self,
            member: EntityRef<C::Member>,
        ) -> Result<Option<ComponentRef<C>>, Error>
        where
            $program: Declares<Entity, C::Member>,
        {
            match self.door() {
                Door::Pin(pin) => pin.component_of::<C>(member),
                Door::Reads(c) => c.component_of::<C>(member),
            }
        }

        /// Evaluated formula value for `field` of row `id`.
        pub fn formula_value<E: WorthEntity, T: FieldType, I>(
            &self,
            id: EntityRef<E>,
            field: FieldRef<E, FormulaField<T>, I>,
        ) -> Result<Disclosed<T>, Error>
        where
            $program: Declares<Entity, E>,
        {
            match self.door() {
                Door::Pin(pin) => pin.formula_value::<E, T, I>(id, field),
                Door::Reads(c) => Err(c.outside(E::ROW_NAME)),
            }
        }
        /// Fold a declared group in its total order. Missing field or owner
        /// rights withhold even the distinction between empty and occupied.
        pub fn reduction<R: WorthReduction>(
            &self,
            at: impl ReductionKey<R::Group>,
        ) -> Result<Whole<R::Summary>, Error>
        where
            $program: Declares<Reduction, R>,
        {
            let group = at.into_group_ref();
            match self.door() {
                Door::Pin(pin) => pin.reduction::<R>(&group),
                Door::Reads(c) => c.reduction::<R>(&group),
            }
        }

        pub fn output<W: SettledProducer>(
            &self,
            subject: impl SubjectRef<$program, Subject = W::Subject>,
        ) -> Result<Option<W::Output>, Error>
        where
            $program: Declares<Producer, W>,
        {
            match self.door() {
                Door::Pin(pin) => {
                    let (id, group) = subject.subject()?;
                    pin.output::<W>(id, group, |_| {})
                }
                Door::Reads(c) => c.output::<$program, W>(subject),
            }
        }
        pub fn check<W: WorthCheck>(
            &self,
            subject: impl SubjectRef<$program, Subject = W::Subject>,
        ) -> Result<CheckVerdict, Error>
        where
            $program: Declares<Producer, W>,
        {
            super::PinnedCore::verdict::<W>(self.output::<W>(subject))
        }

        /// Read the first page in the declared order.
        pub fn query<Q: PageSpec>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
        where
            $program: Declares<Query, Q>,
        {
            self.page(query, None, None)
        }

        /// Continue in the authenticated order of the original request.
        pub fn query_after<Q: PageSpec>(
            &self,
            query: Q,
            after: &Cursor,
        ) -> Result<QueryPage<Q::From>, Error>
        where
            $program: Declares<Query, Q>,
        {
            self.page(query, Some(after), None)
        }

        /// One bounded page. The host caps the limit at the declared size.
        pub fn page<Q: PageSpec>(
            &self,
            query: Q,
            after: Option<&Cursor>,
            limit: Option<NonZeroUsize>,
        ) -> Result<QueryPage<Q::From>, Error>
        where
            $program: Declares<Query, Q>,
        {
            let window = after.map_or(Window::First, Window::After);
            match self.door() {
                Door::Pin(pin) => pin.run_query(query, window, limit),
                Door::Reads(c) => c.run_query(query, window, limit),
            }
        }

        /// All disclosed matches in declared order under one release fence.
        pub fn query_all<Q: PageSpec>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
        where
            $program: Declares<Query, Q>,
        {
            match self.door() {
                Door::Pin(pin) => pin.run_query(query, Window::All, None),
                Door::Reads(c) => c.run_query(query, Window::All, None),
            }
        }

        pub fn search<I: WorthIndex<On: WorthEntity>>(
            &self,
            terms: &[&str],
            limit: usize,
        ) -> Result<Vec<Ranked<I::On>>, Error>
        where
            $program: Declares<Index, I>,
        {
            match self.door() {
                Door::Pin(pin) => pin.search::<I>(terms, limit),
                Door::Reads(c) => Err(c.outside(I::INDEX.name())),
            }
        }

        neighborhood!(neighbors, From, To, Out);
        neighborhood!(neighbors_in, To, From, In);

        /// Open the blob selected by the disclosed field on this snapshot.
        pub fn open_blob<E: WorthEntity + WorthRow, F: BlobSlot, I>(
            &self,
            id: EntityRef<E>,
            field: FieldRef<E, F, I>,
        ) -> Result<Option<BlobReader>, Error>
        where
            $program: Declares<Entity, E>,
        {
            match self.door() {
                Door::Pin(pin) => pin.open_blob::<E, F, I>(id, field),
                Door::Reads(c) => Err(c.outside(E::ROW_NAME)),
            }
        }
    };
}
impl<P> ReadHead<P> {
    disclosed_reads!(P);
}
impl<P> WorldRead<'_, P> {
    disclosed_reads!(P);
}
impl<P, Qn> Reads<'_, P, Qn> {
    disclosed_reads!(P);
}
