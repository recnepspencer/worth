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
    EdgeDirection, EntityLineage, EntityName, NameSelection, ResolvedName, WalkLimit,
};

use crate::disclose::DisclosedEntity;
use crate::read::{Confined, EdgeChange, PinnedSnapshot, RowChange, Walk};

impl<P, W> RuntimeReadOps<P> for Confined<'_, P, W> {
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
        self.inner.get_child::<E>(owner, key)
    }
    fn runtime_lineage_of<E: WorthEntity>(
        &self,
        _entity: EntityRef<E>,
    ) -> Result<Option<EntityLineage<EntityRef<E>>>, Error>
    where
        P: Declares<Entity, E>,
    {
        Err(self.inner.outside(E::ROW_NAME))
    }
    fn runtime_verify_name(&self, _bytes: [u8; 32]) -> Result<EntityName, Error> {
        Err(self.inner.outside("persistent name"))
    }
    fn runtime_resolve_stored_name(
        &self,
        bytes: [u8; 32],
        sel: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        self.inner.resolve_stored_name(bytes, sel)
    }
    fn runtime_resolve_stored_side<S: SplitsWith<D>, D: WorthNameDiscriminator<Role = S::Role>>(
        &self,
        bytes: [u8; 32],
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, Error>
    where
        S::Target: WorthEntity,
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        self.inner.resolve_side::<S, D>(bytes, role, side)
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
        self.inner.picked(row, field)
    }
    fn runtime_broken_references<G: WorthReferenceGate, O: WorthEntity>(
        &self,
        _owner: EntityRef<O>,
    ) -> Result<Vec<BrokenPick>, Error>
    where
        P: Declares<Entity, O>,
    {
        Err(self.inner.outside(O::ROW_NAME))
    }
    fn runtime_project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.inner.project::<M>(id)
    }
    fn runtime_project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.inner.project_many::<M>(refs)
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
        self.inner
            .batch::<R, _, M>(sources, EdgeDirection::Out, rows)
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
        self.inner
            .batch::<R, _, M>(sources, EdgeDirection::In, rows)
    }
    fn runtime_edge<R: WorthRelation>(
        &self,
        _from: EntityRef<R::From>,
        _to: EntityRef<R::To>,
    ) -> Result<bool, Error>
    where
        P: Declares<Relation, R>,
    {
        Err(self.inner.outside(R::RELATION.name()))
    }
    fn runtime_walk<R>(
        &self,
        _from: EntityRef<R::From>,
        _direction: EdgeDirection,
        _limit: WalkLimit,
    ) -> Result<Self::Walk<R::From>, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
        P: Declares<Relation, R>,
    {
        Err(self.inner.outside(R::RELATION.name()))
    }
    fn runtime_reaches<R: WorthReach>(
        &self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<Reach, R>,
    {
        self.inner.reaches::<R>(from, to)
    }
    fn runtime_partition<E: WorthEntity>(
        &self,
        _scope: ScopeKey,
    ) -> Result<Vec<Self::Disclosed<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        Err(self.inner.outside(E::ROW_NAME))
    }
    fn runtime_pairs<WP: WorthPairProducer>(
        &self,
        query: PairQuery<WP>,
    ) -> Result<RawSettledPage<WP::Row, Self::Disclosed<WP::Row>>, Error>
    where
        P: Declares<PairProducer, WP>,
    {
        let page = self.inner.pairs::<WP>(query)?;
        Ok((page.rows, page.gaps))
    }
    fn runtime_settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: &RawIndexProbe,
    ) -> Result<RawSettledPage<I::On, Self::Disclosed<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        let page = self.inner.settled::<I>(probe)?;
        Ok((page.rows, page.gaps))
    }
    fn runtime_diff_from(&self, _earlier: &Self::Snapshot) -> Result<Vec<Self::RowChange>, Error> {
        Err(self.inner.outside("diff_from"))
    }
    fn runtime_edge_diff_from(
        &self,
        _earlier: &Self::Snapshot,
    ) -> Result<Vec<Self::EdgeChange>, Error> {
        Err(self.inner.outside("edge_diff_from"))
    }
}
