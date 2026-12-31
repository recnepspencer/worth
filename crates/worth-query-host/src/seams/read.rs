//! Operator read runtime trait implementations for `PinnedSnapshot`,
//! `PreviewSnapshot`, and `Confined`.

use worth_id::{EntityId, ScopeKey};
use worth_query_decl::lowering::{
    ClassChild, Declares, Entity, FieldRef, Index, NameField, Naming, PairProducer, RawIndexProbe,
    Reach, Relation, SplitsWith, WorthEntity, WorthIndex, WorthKey, WorthNameDiscriminator,
    WorthNamingScheme, WorthPairProducer, WorthProjection, WorthReach, WorthReferenceGate,
    WorthRelation, WorthSettledRow,
};
use worth_query_decl::EntityRef;
use worth_query_runtime::{
    BrokenPick, Error, NeighborBatch, PairQuery, Picked, RawSettledPage, RuntimeReadOps,
};
use worth_relational::{
    EdgeDirection, EntityLineage, EntityName, NameSelection, PageRoutes, ResolvedName, WalkLimit,
};

use crate::disclose::DisclosedEntity;
use crate::read::{
    EdgeChange, PairsOf, PinnedCore, PinnedSnapshot, PreviewSnapshot, RowChange, Walk,
};

fn read_pin_get_child<E: ClassChild>(
    pin: &PinnedCore,
    owner: EntityRef<E::Owner>,
    key: &E::Key,
) -> Result<Option<EntityRef<E>>, Error>
where
    E::Key: WorthKey,
{
    let encoded = WorthKey::encode_key(key)?;
    let id = EntityRef::new(worth_relational::class_child_id(
        E::ENTITY.table(),
        owner.id(),
        encoded.as_bytes(),
    ))?;
    Ok(pin.exists::<E>(id)?.then_some(id))
}

macro_rules! impl_pin_read_ops {
    ($ty:ty, $pin:ident) => {
        impl<P> RuntimeReadOps<P> for $ty {
            type Snapshot = PinnedSnapshot<P>;
            type Disclosed<E> = DisclosedEntity<E>;
            type Walk<E> = Walk<E>;
            type RowChange = RowChange;
            type EdgeChange = EdgeChange;

            fn runtime_get_child<E: ClassChild>(
                &self,
                owner: EntityRef<E::Owner>,
                key: &E::Key,
            ) -> Result<Option<EntityRef<E>>, Error>
            where
                P: Declares<Entity, E>,
                E::Key: WorthKey,
            {
                read_pin_get_child::<E>($pin(self), owner, key)
            }
            fn runtime_lineage_of<E: WorthEntity>(
                &self,
                entity: EntityRef<E>,
            ) -> Result<Option<EntityLineage<EntityRef<E>>>, Error>
            where
                P: Declares<Entity, E>,
            {
                $pin(self).lineage_of::<E>(entity)
            }
            fn runtime_verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
                $pin(self).verify_name(bytes)
            }
            fn runtime_resolve_stored_name(
                &self,
                bytes: [u8; 32],
                sel: NameSelection<'_>,
            ) -> Result<ResolvedName<EntityId>, Error> {
                $pin(self)
                    .resolve_stored_name(worth_value::PersistentNameId::from_bytes(bytes), sel)
            }
            fn runtime_resolve_stored_side<
                S: SplitsWith<D>,
                D: WorthNameDiscriminator<Role = S::Role>,
            >(
                &self,
                bytes: [u8; 32],
                role: S::Role,
                side: &D,
            ) -> Result<ResolvedName<EntityId>, Error>
            where
                S::Target: WorthEntity,
                P: Declares<Naming, S> + Declares<Entity, S::Target>,
            {
                $pin(self).resolve_stored_side::<S, D>(
                    worth_value::PersistentNameId::from_bytes(bytes),
                    role,
                    side,
                )
            }
            fn runtime_picked<E: WorthEntity, F: NameField, const I: u16>(
                &self,
                row: EntityRef<E>,
                field: FieldRef<E, F, I>,
            ) -> Result<Picked<<F::Scheme as WorthNamingScheme>::Target>, Error>
            where
                P: Declares<Entity, E>,
                <F::Scheme as WorthNamingScheme>::Target: WorthEntity,
            {
                $pin(self).picked(row, field)
            }
            fn runtime_broken_references<G: WorthReferenceGate, O: WorthEntity>(
                &self,
                owner: EntityRef<O>,
            ) -> Result<Vec<BrokenPick>, Error>
            where
                P: Declares<Entity, O>,
            {
                $pin(self).broken_references::<G, O>(owner)
            }
            fn runtime_project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
            where
                P: Declares<Entity, M::Of>,
            {
                $pin(self).project::<M>(id)
            }
            fn runtime_project_many<M: WorthProjection>(
                &self,
                refs: &[EntityRef<M::Of>],
            ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error>
            where
                P: Declares<Entity, M::Of>,
            {
                $pin(self).project_many::<M>(refs)
            }
            fn runtime_neighbors_many<R, M>(
                &self,
                sources: &[EntityRef<R::From>],
                rows: usize,
            ) -> Result<NeighborBatch<R::From, M>, Error>
            where
                R: WorthRelation,
                M: WorthProjection<Of = R::To>,
                P: Declares<Relation, R>,
            {
                $pin(self).batch::<R, _, M>(sources, EdgeDirection::Out, rows, |_| Ok(()))
            }
            fn runtime_neighbors_in_many<R, M>(
                &self,
                sources: &[EntityRef<R::To>],
                rows: usize,
            ) -> Result<NeighborBatch<R::To, M>, Error>
            where
                R: WorthRelation,
                M: WorthProjection<Of = R::From>,
                P: Declares<Relation, R>,
            {
                $pin(self).batch::<R, _, M>(sources, EdgeDirection::In, rows, |_| Ok(()))
            }
            fn runtime_edge<R: WorthRelation>(
                &self,
                from: EntityRef<R::From>,
                to: EntityRef<R::To>,
            ) -> Result<bool, Error>
            where
                P: Declares<Relation, R>,
            {
                $pin(self).edge::<R>(from, to)
            }
            fn runtime_walk<R>(
                &self,
                from: EntityRef<R::From>,
                direction: EdgeDirection,
                limit: WalkLimit,
            ) -> Result<Self::Walk<R::From>, Error>
            where
                R: WorthRelation<To = <R as WorthRelation>::From>,
                P: Declares<Relation, R>,
            {
                $pin(self).walk::<R>(from, direction, limit)
            }
            fn runtime_reaches<R: WorthReach>(
                &self,
                from: EntityRef<R::Over>,
                to: EntityRef<R::Over>,
            ) -> Result<bool, Error>
            where
                P: Declares<Reach, R>,
            {
                $pin(self).reaches::<R>(from, to)
            }
            fn runtime_partition<E: WorthEntity>(
                &self,
                scope: ScopeKey,
            ) -> Result<Vec<Self::Disclosed<E>>, Error>
            where
                P: Declares<Entity, E>,
            {
                $pin(self).partition::<E>(scope)
            }
            fn runtime_pairs<W: WorthPairProducer>(
                &self,
                query: PairQuery<W>,
            ) -> Result<RawSettledPage<W::Row, Self::Disclosed<W::Row>>, Error>
            where
                P: Declares<PairProducer, W>,
            {
                let asked = PairsOf::from_query::<W>(query)?;
                let page = $pin(self).paired::<W>(&asked, &mut PageRoutes::default())?;
                Ok((page.rows, page.gaps))
            }
            fn runtime_settled<I: WorthIndex<On: WorthSettledRow>>(
                &self,
                probe: &RawIndexProbe,
            ) -> Result<RawSettledPage<I::On, Self::Disclosed<I::On>>, Error>
            where
                P: Declares<Index, I>,
            {
                let page = $pin(self).settled::<I>(probe)?;
                Ok((page.rows, page.gaps))
            }
            fn runtime_diff_from(
                &self,
                earlier: &Self::Snapshot,
            ) -> Result<Vec<Self::RowChange>, Error> {
                $pin(self).row_changes(&earlier.inner)
            }
            fn runtime_edge_diff_from(
                &self,
                earlier: &Self::Snapshot,
            ) -> Result<Vec<Self::EdgeChange>, Error> {
                $pin(self).edge_changes(&earlier.inner)
            }
        }
    };
}

fn pinned_core<P>(s: &PinnedSnapshot<P>) -> &PinnedCore {
    &s.inner
}
fn preview_core<'a, P>(s: &'a PreviewSnapshot<'_, P>) -> &'a PinnedCore {
    s.settled
}

impl_pin_read_ops!(PinnedSnapshot<P>, pinned_core);
impl_pin_read_ops!(PreviewSnapshot<'_, P>, preview_core);
