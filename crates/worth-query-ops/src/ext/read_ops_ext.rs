//! Extended operator read operations over [`PinnedSnapshot`], [`PreviewSnapshot`],
//! and [`Confined`].

use worth_id::{EntityId, ScopeKey};
use worth_query_decl::lowering::{
    ClassChild, Declares, Entity, FieldRef, Index, NameField, Naming, PairProducer, Reach,
    Relation, SplitsWith, WorthEntity, WorthIndex, WorthKey, WorthNameDiscriminator,
    WorthNamingScheme, WorthPairProducer, WorthProjection, WorthReach, WorthReferenceGate,
    WorthRelation, WorthSettledRow,
};
use worth_query_decl::EntityRef;
use worth_query_host::{
    Confined, DisclosedEntity, EdgeChange, Error, PinnedSnapshot, PreviewSnapshot, RowChange, Walk,
};
use worth_query_runtime::{BrokenPick, NeighborBatch, PairQuery, Picked, RuntimeReadOps};
use worth_relational::{
    EdgeDirection, EntityLineage, EntityName, NameSelection, ResolvedName, WalkLimit,
};

use crate::SettledPage;

/// Extended operator and advanced read operations on snapshots and confined readers.
// v2-guard: law-trait
pub trait OpsReadExt<P> {
    fn get_child<E: ClassChild>(
        &self,
        owner: EntityRef<E::Owner>,
        key: &E::Key,
    ) -> Result<Option<EntityRef<E>>, Error>
    where
        P: Declares<Entity, E>,
        E::Key: WorthKey;

    fn lineage_of<E: WorthEntity>(
        &self,
        entity: EntityRef<E>,
    ) -> Result<Option<EntityLineage<EntityRef<E>>>, Error>
    where
        P: Declares<Entity, E>;

    fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error>;

    fn resolve_stored_name(
        &self,
        bytes: [u8; 32],
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error>;

    fn resolve_stored_side<S, D>(
        &self,
        bytes: [u8; 32],
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, Error>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
        P: Declares<Naming, S> + Declares<Entity, S::Target>;

    fn picked<E: WorthEntity, F: NameField, const I: u16>(
        &self,
        row: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Picked<<F::Scheme as WorthNamingScheme>::Target>, Error>
    where
        P: Declares<Entity, E>,
        <F::Scheme as WorthNamingScheme>::Target: WorthEntity;

    fn broken_references<G: WorthReferenceGate, O: WorthEntity>(
        &self,
        owner: EntityRef<O>,
    ) -> Result<Vec<BrokenPick>, Error>
    where
        P: Declares<Entity, O>;

    fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
    where
        P: Declares<Entity, M::Of>;

    fn project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error>
    where
        P: Declares<Entity, M::Of>;

    fn neighbors_many<R, M>(
        &self,
        sources: &[EntityRef<R::From>],
        rows: usize,
    ) -> Result<NeighborBatch<R::From, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::To>,
        P: Declares<Relation, R>;

    fn neighbors_in_many<R, M>(
        &self,
        sources: &[EntityRef<R::To>],
        rows: usize,
    ) -> Result<NeighborBatch<R::To, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::From>,
        P: Declares<Relation, R>;

    fn edge<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<bool, Error>
    where
        P: Declares<Relation, R>;

    fn walk<R>(
        &self,
        from: EntityRef<R::From>,
        direction: EdgeDirection,
        limit: WalkLimit,
    ) -> Result<Walk<R::From>, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
        P: Declares<Relation, R>;

    fn reaches<R: WorthReach>(
        &self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<Reach, R>;

    fn partition<E: WorthEntity>(&self, scope: ScopeKey) -> Result<Vec<DisclosedEntity<E>>, Error>
    where
        P: Declares<Entity, E>;

    fn pairs<W: WorthPairProducer>(
        &self,
        query: PairQuery<W>,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>;

    fn settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: impl Into<I::Probe>,
    ) -> Result<SettledPage<I::On>, Error>
    where
        P: Declares<Index, I>;

    fn diff_from(&self, earlier: &PinnedSnapshot<P>) -> Result<Vec<RowChange>, Error>;
    fn edge_diff_from(&self, earlier: &PinnedSnapshot<P>) -> Result<Vec<EdgeChange>, Error>;
}

macro_rules! impl_ops_read {
    ($([$($gen:ident),*] $ty:ty),* $(,)?) => {
        $(
            impl<$($gen),*> OpsReadExt<P> for $ty {
                fn get_child<E: ClassChild>(
                    &self,
                    owner: EntityRef<E::Owner>,
                    key: &E::Key,
                ) -> Result<Option<EntityRef<E>>, Error>
                where
                    P: Declares<Entity, E>,
                    E::Key: WorthKey,
                {
                    self.runtime_get_child(owner, key)
                }

                fn lineage_of<E: WorthEntity>(
                    &self,
                    entity: EntityRef<E>,
                ) -> Result<Option<EntityLineage<EntityRef<E>>>, Error>
                where
                    P: Declares<Entity, E>,
                {
                    self.runtime_lineage_of(entity)
                }

                fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
                    self.runtime_verify_name(bytes)
                }

                fn resolve_stored_name(
                    &self,
                    bytes: [u8; 32],
                    selection: NameSelection<'_>,
                ) -> Result<ResolvedName<EntityId>, Error> {
                    self.runtime_resolve_stored_name(bytes, selection)
                }

                fn resolve_stored_side<S, D>(
                    &self,
                    bytes: [u8; 32],
                    role: S::Role,
                    side: &D,
                ) -> Result<ResolvedName<EntityId>, Error>
                where
                    S: SplitsWith<D>,
                    S::Target: WorthEntity,
                    D: WorthNameDiscriminator<Role = S::Role>,
                    P: Declares<Naming, S> + Declares<Entity, S::Target>,
                {
                    self.runtime_resolve_stored_side::<S, D>(bytes, role, side)
                }

                fn picked<E: WorthEntity, F: NameField, const I: u16>(
                    &self,
                    row: EntityRef<E>,
                    field: FieldRef<E, F, I>,
                ) -> Result<Picked<<F::Scheme as WorthNamingScheme>::Target>, Error>
                where
                    P: Declares<Entity, E>,
                    <F::Scheme as WorthNamingScheme>::Target: WorthEntity,
                {
                    self.runtime_picked(row, field)
                }

                fn broken_references<G: WorthReferenceGate, O: WorthEntity>(
                    &self,
                    owner: EntityRef<O>,
                ) -> Result<Vec<BrokenPick>, Error>
                where
                    P: Declares<Entity, O>,
                {
                    self.runtime_broken_references::<G, O>(owner)
                }

                fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
                where
                    P: Declares<Entity, M::Of>,
                {
                    self.runtime_project(id)
                }

                fn project_many<M: WorthProjection>(
                    &self,
                    refs: &[EntityRef<M::Of>],
                ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error>
                where
                    P: Declares<Entity, M::Of>,
                {
                    self.runtime_project_many(refs)
                }

                fn neighbors_many<R, M>(
                    &self,
                    sources: &[EntityRef<R::From>],
                    rows: usize,
                ) -> Result<NeighborBatch<R::From, M>, Error>
                where
                    R: WorthRelation,
                    M: WorthProjection<Of = R::To>,
                    P: Declares<Relation, R>,
                {
                    self.runtime_neighbors_many::<R, M>(sources, rows)
                }

                fn neighbors_in_many<R, M>(
                    &self,
                    sources: &[EntityRef<R::To>],
                    rows: usize,
                ) -> Result<NeighborBatch<R::To, M>, Error>
                where
                    R: WorthRelation,
                    M: WorthProjection<Of = R::From>,
                    P: Declares<Relation, R>,
                {
                    self.runtime_neighbors_in_many::<R, M>(sources, rows)
                }

                fn edge<R: WorthRelation>(
                    &self,
                    from: EntityRef<R::From>,
                    to: EntityRef<R::To>,
                ) -> Result<bool, Error>
                where
                    P: Declares<Relation, R>,
                {
                    self.runtime_edge::<R>(from, to)
                }

                fn walk<R>(
                    &self,
                    from: EntityRef<R::From>,
                    direction: EdgeDirection,
                    limit: WalkLimit,
                ) -> Result<Walk<R::From>, Error>
                where
                    R: WorthRelation<To = <R as WorthRelation>::From>,
                    P: Declares<Relation, R>,
                {
                    self.runtime_walk::<R>(from, direction, limit)
                }

                fn reaches<R: WorthReach>(
                    &self,
                    from: EntityRef<R::Over>,
                    to: EntityRef<R::Over>,
                ) -> Result<bool, Error>
                where
                    P: Declares<Reach, R>,
                {
                    self.runtime_reaches::<R>(from, to)
                }

                fn partition<E: WorthEntity>(
                    &self,
                    scope: ScopeKey,
                ) -> Result<Vec<DisclosedEntity<E>>, Error>
                where
                    P: Declares<Entity, E>,
                {
                    self.runtime_partition(scope)
                }

                fn pairs<W: WorthPairProducer>(
                    &self,
                    query: PairQuery<W>,
                ) -> Result<SettledPage<W::Row>, Error>
                where
                    P: Declares<PairProducer, W>,
                {
                    let (rows, gaps) = self.runtime_pairs(query)?;
                    Ok(SettledPage { rows, gaps })
                }

                fn settled<I: WorthIndex<On: WorthSettledRow>>(
                    &self,
                    probe: impl Into<I::Probe>,
                ) -> Result<SettledPage<I::On>, Error>
                where
                    P: Declares<Index, I>,
                {
                    let raw = I::lower_probe(probe.into())?;
                    let (rows, gaps) = self.runtime_settled::<I>(&raw)?;
                    Ok(SettledPage { rows, gaps })
                }

                fn diff_from(&self, earlier: &PinnedSnapshot<P>) -> Result<Vec<RowChange>, Error> {
                    self.runtime_diff_from(earlier)
                }

                fn edge_diff_from(
                    &self,
                    earlier: &PinnedSnapshot<P>,
                ) -> Result<Vec<EdgeChange>, Error> {
                    self.runtime_edge_diff_from(earlier)
                }
            }
        )*
    };
}

impl_ops_read!(
    [P] PinnedSnapshot<P>,
    [P] PreviewSnapshot<'_, P>,
    [P, C] Confined<'_, P, C>,
);
