//! Operator read, compute, and memo-persistence internal seams implemented by
//! `PinnedSnapshot`, `PreviewSnapshot`, and `Confined`.

use std::sync::Arc;

use worth_exec::Work;
use worth_id::{EntityId, ScopeKey};
use worth_query_decl::lowering::{
    ClassChild, Declares, Entity, FamilyAnswer, FieldRef, Fold, FoldSubject, Index, NameField,
    Naming, PairProducer, Producer, RawIndexProbe, Reach, ReaderFold, Reduced, Relation,
    ReleasedFold, SplitsWith, WorthAnswer, WorthEntity, WorthFold, WorthIndex, WorthKey,
    WorthNameDiscriminator, WorthNamingScheme, WorthPairProducer, WorthProjection, WorthReach,
    WorthRecipe, WorthReferenceGate, WorthRelation, WorthSettledRow,
};
use worth_query_decl::{Answer, EntityRef, NamedRef};
use worth_relational::{
    ClassOwner, EdgeDirection, EntityLineage, EntityName, NameSelection, ResolvedName, WalkLimit,
};

use super::drivers::RawSettledPage;
use crate::{
    BrokenPick, Core, DisclosureFingerprint, Error, NeighborBatch, PairQuery, Picked, WalkRelation,
};

/// Operator and advanced read seam implemented by `PinnedSnapshot`, `PreviewSnapshot`,
/// and `Confined`.
// v2-guard: law-trait
pub trait RuntimeReadOps<P> {
    type Snapshot;
    type Disclosed<E>;
    type Walk<E>;
    type RowChange;
    type EdgeChange;

    fn runtime_get_child<E: ClassChild>(
        &self,
        owner: EntityRef<E::Owner>,
        key: &E::Key,
    ) -> Result<Option<EntityRef<E>>, Error>
    where
        P: Declares<Entity, E>,
        E::Key: WorthKey;

    fn runtime_lineage_of<E: WorthEntity>(
        &self,
        entity: EntityRef<E>,
    ) -> Result<Option<EntityLineage<EntityRef<E>>>, Error>
    where
        P: Declares<Entity, E>;

    fn runtime_verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error>;
    fn runtime_resolve_stored_name(
        &self,
        bytes: [u8; 32],
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error>;
    fn runtime_resolve_stored_side<S, D>(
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

    fn runtime_picked<E: WorthEntity, F: NameField, const I: u16>(
        &self,
        row: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Picked<<F::Scheme as WorthNamingScheme>::Target>, Error>
    where
        P: Declares<Entity, E>,
        <F::Scheme as WorthNamingScheme>::Target: WorthEntity;

    fn runtime_broken_references<G: WorthReferenceGate, O: WorthEntity>(
        &self,
        owner: EntityRef<O>,
    ) -> Result<Vec<BrokenPick>, Error>
    where
        P: Declares<Entity, O>;

    fn runtime_project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
    where
        P: Declares<Entity, M::Of>;

    fn runtime_project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error>
    where
        P: Declares<Entity, M::Of>;

    fn runtime_neighbors_many<R, M>(
        &self,
        sources: &[EntityRef<R::From>],
        rows: usize,
    ) -> Result<NeighborBatch<R::From, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::To>,
        P: Declares<Relation, R>;

    fn runtime_neighbors_in_many<R, M>(
        &self,
        sources: &[EntityRef<R::To>],
        rows: usize,
    ) -> Result<NeighborBatch<R::To, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::From>,
        P: Declares<Relation, R>;

    fn runtime_edge<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<bool, Error>
    where
        P: Declares<Relation, R>;

    fn runtime_walk<R>(
        &self,
        from: EntityRef<R::From>,
        direction: EdgeDirection,
        limit: WalkLimit,
    ) -> Result<Self::Walk<R::From>, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
        P: Declares<Relation, R>;

    fn runtime_reaches<R: WorthReach>(
        &self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<Reach, R>;

    fn runtime_partition<E: WorthEntity>(
        &self,
        scope: ScopeKey,
    ) -> Result<Vec<Self::Disclosed<E>>, Error>
    where
        P: Declares<Entity, E>;

    fn runtime_pairs<W: WorthPairProducer>(
        &self,
        query: PairQuery<W>,
    ) -> Result<RawSettledPage<W::Row, Self::Disclosed<W::Row>>, Error>
    where
        P: Declares<PairProducer, W>;

    fn runtime_settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: &RawIndexProbe,
    ) -> Result<RawSettledPage<I::On, Self::Disclosed<I::On>>, Error>
    where
        P: Declares<Index, I>;

    fn runtime_diff_from(&self, earlier: &Self::Snapshot) -> Result<Vec<Self::RowChange>, Error>;
    fn runtime_edge_diff_from(
        &self,
        earlier: &Self::Snapshot,
    ) -> Result<Vec<Self::EdgeChange>, Error>;
}

/// Internal compute, fold, memo-persistence, and pin inspection seam implemented
/// by `PinnedSnapshot` (and `PreviewSnapshot` for compute jobs).
// v2-guard: law-trait
pub trait RuntimeComputeOps<P> {
    type Walk<E>;
    type Standing<A: WorthAnswer>;

    fn runtime_standing<A: WorthAnswer>(
        &self,
        work: &Work,
        row: EntityRef<A>,
    ) -> Result<Option<Self::Standing<A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>;

    fn runtime_ask<W: WorthRecipe>(
        &self,
        work: &Work,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>;

    fn runtime_ask_each<W: WorthRecipe>(
        &self,
        work: &Work,
        questions: &[W::Question],
    ) -> Result<Vec<Answer<W::Output, W::Refusal>>, Error>
    where
        P: Declares<Producer, W>;

    fn runtime_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        work: &Work,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Reduced<F::Summary>, Error>
    where
        P: Declares<Fold, F>;

    fn runtime_persist_ask<W: WorthRecipe>(
        &self,
        core: &Arc<Core>,
        work: &Work,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>;

    fn runtime_persist_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        core: &Arc<Core>,
        work: &Work,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Reduced<F::Summary>, Error>
    where
        P: Declares<Fold, F>;

    fn runtime_released_fold<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Option<F::Summary>, Error>
    where
        P: Declares<Fold, F>;

    fn runtime_component<E: WorthEntity>(
        &self,
        from: EntityRef<E>,
        relations: &[WalkRelation<P, E>],
        rows: usize,
        edges: usize,
    ) -> Result<Self::Walk<E>, Error>
    where
        P: Declares<Entity, E>;

    fn runtime_named<S: WorthNamingScheme<Target: WorthEntity>>(
        &self,
        row: EntityRef<S::Target>,
    ) -> Result<NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>;

    fn runtime_disclosure_fingerprint(&self) -> Result<DisclosureFingerprint, Error>;
    fn runtime_has_unrestricted_read_disclosure(&self) -> Result<bool, Error>;
    fn runtime_class_owner(&self, entity: EntityId) -> Result<ClassOwner, Error>;
    fn runtime_answer_family<A: FamilyAnswer>(
        &self,
        row: EntityRef<A>,
    ) -> Result<Option<(bool, worth_value::RawBytes)>, Error>
    where
        P: Declares<Entity, A>;
    fn runtime_core_ref(&self) -> Result<Arc<Core>, Error>;
}
