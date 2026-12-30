//! The common disclosed reads. The private key prevents a generic reader
//! from extracting a cloneable pin out of a borrowed preview.
use worth_id::{EntityId, ScopeKey, Stamp};
use worth_query_decl::{
    AllOpen, BlobSlot, CheckVerdict, Declares, Entity, EntityRef, FieldRef, Index, Naming,
    Producer, Query, Record, Relation, SplitsWith, WorthAspect, WorthCheck, WorthEntity,
    WorthIndex, WorthNameDiscriminator, WorthProducer, WorthProjection, WorthQuery, WorthRelation,
    WorthRow,
};
use worth_relational::{
    EdgeDirection, EntityLineage, EntityName, NameSelection, ResolvedName, WalkLimit,
};
use worth_store::BlobReader;

use super::{
    Confined, NeighborBatch, PinnedSnapshot, PreviewSnapshot, ProduceError, Reading, Walk,
};
use crate::disclose::{DisclosedEntity, IndexProbe};
use crate::query::{Cursor, QueryPage, Ranked};
use crate::Error;

mod sealed {
    use super::{PinnedSnapshot, PreviewSnapshot};
    use std::borrow::Cow;

    pub struct Key(());
    pub(super) const ACCESS: Key = Key(());
    // v2-guard: law-trait
    pub trait Source<P> {
        fn source(&self, key: Key) -> Cow<'_, PinnedSnapshot<P>>;
    }

    impl<P> Source<P> for PinnedSnapshot<P> {
        #[inline]
        fn source(&self, _: Key) -> Cow<'_, PinnedSnapshot<P>> {
            Cow::Borrowed(self)
        }
    }
    impl<P> Source<P> for PreviewSnapshot<'_, P> {
        #[inline]
        fn source(&self, _: Key) -> Cow<'_, PinnedSnapshot<P>> {
            Cow::Owned(PinnedSnapshot::from_inner(self.settled.clone()))
        }
    }
}

/// Disclosed reads common to a published pin and a borrowed settled preview.
/// A preview cannot be cloned, persisted or used to read live lease state.
// v2-guard: law-trait
pub trait SnapshotRead<P>: sealed::Source<P> {
    /// Look up an owner-relative occurrence. Invisible and absent children coincide.
    fn class_child_keyed<E: worth_query_decl::ClassChild>(
        &self,
        owner: EntityRef<E::Owner>,
        key: &[u8],
    ) -> Result<Option<EntityRef<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        let id = EntityRef::new(worth_relational::class_child_id(
            E::ENTITY.table(),
            owner.id(),
            key,
        ))?;
        Ok(self.source(sealed::ACCESS).exists(id)?.then_some(id))
    }

    /// As [`PinnedSnapshot::name_of`].
    fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        self.source(sealed::ACCESS).name_of(entity)
    }

    /// As [`PinnedSnapshot::lineage_of`].
    fn lineage_of<E: WorthEntity>(
        &self,
        entity: EntityRef<E>,
    ) -> Result<Option<EntityLineage<EntityRef<E>>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.source(sealed::ACCESS).lineage_of(entity)
    }

    /// As [`PinnedSnapshot::verify_name`].
    fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        self.source(sealed::ACCESS).verify_name(bytes)
    }

    /// Resolve a pick against this snapshot, including staged changes.
    fn picked<E: WorthEntity, F: worth_query_decl::NameField, const I: u16>(
        &self,
        row: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<super::Picked<<F::Scheme as worth_query_decl::WorthNamingScheme>::Target>, Error>
    where
        P: Declares<Entity, E>,
        <F::Scheme as worth_query_decl::WorthNamingScheme>::Target: WorthEntity,
    {
        self.source(sealed::ACCESS).picked(row, field)
    }

    /// Visible broken obligations in the staged or pinned destination.
    fn broken_references<G: worth_query_decl::WorthReferenceGate, O: WorthEntity>(
        &self,
        owner: EntityRef<O>,
    ) -> Result<Vec<super::BrokenPick>, Error>
    where
        P: Declares<Entity, O>,
    {
        self.source(sealed::ACCESS).broken_references::<G, O>(owner)
    }

    /// As [`PinnedSnapshot::resolve_name`].
    fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        self.source(sealed::ACCESS).resolve_name(name, selection)
    }

    /// As [`PinnedSnapshot::resolve_side`].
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
        self.source(sealed::ACCESS)
            .resolve_side::<S, D>(name, role, side)
    }

    /// Run the same [`Confined`] callback as [`PinnedSnapshot::produce`].
    /// A preview answers this reading and nested demands from a committed
    /// memo its changes leave valid, and records nothing in the home.
    fn produce<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        self.source(sealed::ACCESS).produce::<W>(reading, produce)
    }

    /// As [`PinnedSnapshot::get`].
    fn get<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.source(sealed::ACCESS).get(id)
    }

    /// As [`PinnedSnapshot::row`].
    fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<Entity, E>,
    {
        self.source(sealed::ACCESS).row(id)
    }

    /// As [`PinnedSnapshot::view`].
    fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        self.source(sealed::ACCESS).view(id)
    }

    /// As [`PinnedSnapshot::exists`].
    fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<Entity, E>,
    {
        self.source(sealed::ACCESS).exists(id)
    }

    /// As [`PinnedSnapshot::stamp`]: the stamp the settled head gives the
    /// row, a previewed write's included.
    fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.source(sealed::ACCESS).stamp(id)
    }

    /// As [`PinnedSnapshot::aspect`].
    fn aspect<R: WorthAspect>(
        &self,
        entity: EntityRef<R::Of>,
    ) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<Record, R>,
    {
        self.source(sealed::ACCESS).aspect(entity)
    }

    /// As [`PinnedSnapshot::produced`]: the output the preview settled,
    /// read from memory when it is a blob the preview stored.
    fn produced<W: WorthProducer>(
        &self,
        entity: impl worth_query_decl::SubjectRef<P>,
    ) -> Result<Option<W::Output>, Error>
    where
        P: Declares<Producer, W>,
    {
        self.source(sealed::ACCESS).produced::<W>(entity)
    }

    /// As [`PinnedSnapshot::check`].
    fn check<W: WorthCheck>(
        &self,
        subject: impl worth_query_decl::SubjectRef<P, Subject = W::Subject>,
    ) -> Result<CheckVerdict, Error>
    where
        P: Declares<Producer, W>,
    {
        self.source(sealed::ACCESS).check::<W>(subject)
    }

    /// As [`PinnedSnapshot::project`].
    fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.source(sealed::ACCESS).project(id)
    }

    /// As [`PinnedSnapshot::project_many`].
    fn project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.source(sealed::ACCESS).project_many(refs)
    }

    /// As [`PinnedSnapshot::query`].
    fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.source(sealed::ACCESS).query(query)
    }

    /// As [`PinnedSnapshot::query_after`].
    fn query_after<Q: WorthQuery>(
        &self,
        query: Q,
        cursor: &Cursor,
    ) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.source(sealed::ACCESS).query_after(query, cursor)
    }

    /// As [`PinnedSnapshot::search`].
    fn search<I: WorthIndex<On: WorthEntity>>(
        &self,
        terms: &[&str],
        limit: usize,
    ) -> Result<Vec<Ranked<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        self.source(sealed::ACCESS).search::<I>(terms, limit)
    }

    /// As [`PinnedSnapshot::probe`].
    fn probe<I: WorthIndex<On: WorthEntity>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        self.source(sealed::ACCESS).probe::<I>(probe)
    }

    /// As [`PinnedSnapshot::neighbors`].
    fn neighbors<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<Walk<R::To>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.source(sealed::ACCESS).neighbors::<R>(from, rows)
    }

    /// As [`PinnedSnapshot::neighbors_in`].
    fn neighbors_in<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<Walk<R::From>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.source(sealed::ACCESS).neighbors_in::<R>(to, rows)
    }

    /// As [`PinnedSnapshot::edge`].
    fn edge<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<bool, Error>
    where
        P: Declares<Relation, R>,
    {
        self.source(sealed::ACCESS).edge::<R>(from, to)
    }

    /// As [`PinnedSnapshot::walk`].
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
        self.source(sealed::ACCESS)
            .walk::<R>(from, direction, limit)
    }

    /// As [`PinnedSnapshot::reaches`].
    #[must_use = "an incomplete traversal cannot establish absence"]
    fn reaches<R: worth_query_decl::WorthReach>(
        &self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<worth_query_decl::Reach, R>,
    {
        self.source(sealed::ACCESS).reaches::<R>(from, to)
    }

    /// As [`PinnedSnapshot::open_blob`]: a blob the preview stored is read
    /// from memory, any other from the home.
    fn open_blob<E: WorthEntity + WorthRow, F: BlobSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Option<BlobReader>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.source(sealed::ACCESS).open_blob(id, field)
    }

    /// As [`PinnedSnapshot::neighbors_many`](crate::PinnedSnapshot::neighbors_many).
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
        self.source(sealed::ACCESS)
            .neighbors_many::<R, M>(sources, rows)
    }

    /// As [`PinnedSnapshot::neighbors_in_many`](crate::PinnedSnapshot::neighbors_in_many).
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
        self.source(sealed::ACCESS)
            .neighbors_in_many::<R, M>(sources, rows)
    }

    /// As [`PinnedSnapshot::partition`](crate::PinnedSnapshot::partition).
    fn partition<E: WorthEntity>(&self, scope: ScopeKey) -> Result<Vec<DisclosedEntity<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.source(sealed::ACCESS).partition(scope)
    }
    /// Return all disclosed matches in query order under one release fence.
    fn query_all<Q: WorthQuery>(&self, query: Q) -> Result<Vec<DisclosedEntity<Q::From>>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.source(sealed::ACCESS).query_all(query)
    }

    /// As [`PinnedSnapshot::try_produce`]. Preview demands never publish.
    fn try_produce<W: WorthProducer, E>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, E>,
    ) -> Result<W::Output, ProduceError<E>>
    where
        P: Declares<Producer, W>,
    {
        self.source(sealed::ACCESS)
            .try_produce::<W, E>(reading, produce)
    }
}
impl<P> SnapshotRead<P> for PinnedSnapshot<P> {}
impl<P> SnapshotRead<P> for PreviewSnapshot<'_, P> {}
