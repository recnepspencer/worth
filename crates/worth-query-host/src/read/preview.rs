//! The settled head of an action or merge, readable only while its
//! `inspect` runs: [`PreviewSnapshot`].

mod batch;

use worth_id::{EntityId, Stamp};
use worth_query_decl::{
    AllOpen, BlobSlot, Declares, Entity, EntityRef, FieldRef, Index, Naming, Producer, Query,
    Record, Relation, SplitsWith, WorthAspect, WorthEntity, WorthIndex, WorthNameDiscriminator,
    WorthProducer, WorthProjection, WorthQuery, WorthRelation, WorthRow,
};
use worth_relational::{
    EntityLineage, EntityName, NameSelection, ResolvedName, WalkDirection, WalkLimit,
};
use worth_store::BlobReader;

use super::{Confined, PinnedSnapshot, Reading, Walk};
use crate::disclose::{DisclosedEntity, IndexProbe};
use crate::query::{Cursor, QueryPage, Ranked};
use crate::Error;

/// The settled head lent by [`Session::preview_act`](crate::Session::preview_act)
/// or [`MergeReview::with_candidate`](crate::MergeReview::with_candidate) for
/// the call alone. That head was never published: it reads as a
/// [`PinnedSnapshot`] does, yet it is no snapshot of the home. It cannot be
/// cloned, kept or returned. It has no lease and never reaches
/// [`Home::produce_persisted`](crate::Home::produce_persisted).
///
/// Its reads are those of a pinned snapshot:
///
/// ```
/// # use worth_query_decl::*;
/// # use worth_query_host::{Error, Home, LeaseState, PrincipalId, Reading, Session};
/// # #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
/// # #[derive(WorthProducer)]
/// # #[worth(producer = "tag.count", evaluation = fresh, output = i64, reads(Tag))]
/// # pub struct Count;
/// # #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
/// # worth_program! {
/// #     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
/// #     producers: [Count], authorization: BranchAuthorization::all_from(RebacPolicy::new()),
/// # }
/// fn code(session: &Session<Tags>, tag: EntityRef<Tag>) -> Result<i64, Error> {
///     session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| {
///         seen.produce::<Count>(Reading::for_rows(b"", &[tag.id()]), |c| Ok(c.row(tag)?.code))
///     })
/// }
/// fn persisted(home: &Home<Tags>, session: &Session<Tags>) -> Result<i64, Error> {
///     home.produce_persisted::<Count>(&session.pin()?, Reading::whole_tables(b""), |_| Ok(0))
/// }
/// fn leased(session: &Session<Tags>, subject: PrincipalId) -> Result<Option<LeaseState>, Error> {
///     session.pin()?.lease(subject)
/// }
/// ```
///
/// But it never outlives `inspect`:
///
/// ```compile_fail
/// # use worth_query_decl::*;
/// # use worth_query_host::Session;
/// # #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
/// # #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
/// # worth_program! {
/// #     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
/// #     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
/// # }
/// fn kept(session: &Session<Tags>, tag: EntityRef<Tag>) {
///     let _ = session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| Ok(seen));
/// }
/// ```
///
/// is never cloned out of it:
///
/// ```compile_fail
/// # use worth_query_decl::*;
/// # use worth_query_host::{PreviewSnapshot, Session};
/// # #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
/// # #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
/// # worth_program! {
/// #     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
/// #     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
/// # }
/// fn cloned(session: &Session<Tags>, tag: EntityRef<Tag>) {
///     let _ = session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| {
///         Ok(PreviewSnapshot::clone(seen))
///     });
/// }
/// ```
///
/// and never persists a reading:
///
/// ```compile_fail
/// # use worth_query_decl::*;
/// # use worth_query_host::{Error, Home, Reading, Session};
/// # #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
/// # #[derive(WorthProducer)]
/// # #[worth(producer = "tag.count", evaluation = fresh, output = i64, reads(Tag))]
/// # pub struct Count;
/// # #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
/// # worth_program! {
/// #     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
/// #     producers: [Count], authorization: BranchAuthorization::all_from(RebacPolicy::new()),
/// # }
/// fn persisted(home: &Home<Tags>, session: &Session<Tags>, tag: EntityRef<Tag>) {
///     let _ = session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| {
///         home.produce_persisted::<Count>(seen, Reading::whole_tables(b""), |_| Ok(0))
///     });
/// }
/// ```
///
/// nor reads the live Home lease state a pinned snapshot can:
///
/// ```compile_fail
/// # use worth_query_decl::*;
/// # use worth_query_host::{PrincipalId, Session};
/// # #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
/// # #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
/// # worth_program! {
/// #     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
/// #     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
/// # }
/// fn leased(session: &Session<Tags>, tag: EntityRef<Tag>, subject: PrincipalId) {
///     let _ = session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| {
///         seen.lease(subject)
///     });
/// }
/// ```
pub struct PreviewSnapshot<'a, P> {
    pub(crate) settled: &'a PinnedSnapshot<P>,
}

impl<'a, P> PreviewSnapshot<'a, P> {
    pub(crate) fn lend(settled: &'a PinnedSnapshot<P>) -> Self {
        Self { settled }
    }

    /// As [`PinnedSnapshot::name_of`].
    pub fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        self.settled.name_of(entity)
    }

    /// As [`PinnedSnapshot::lineage_of`].
    pub fn lineage_of<E: WorthEntity>(
        &self,
        entity: EntityRef<E>,
    ) -> Result<Option<EntityLineage<EntityRef<E>>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.settled.lineage_of(entity)
    }

    /// As [`PinnedSnapshot::verify_name`].
    pub fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        self.settled.verify_name(bytes)
    }

    /// As [`PinnedSnapshot::resolve_name`].
    pub fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        self.settled.resolve_name(name, selection)
    }

    /// As [`PinnedSnapshot::resolve_side`].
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
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        self.settled.resolve_side::<S, D>(name, role, side)
    }

    /// Run the same [`Confined`] callback as [`PinnedSnapshot::produce`].
    /// This reading and all nested demands bypass the home's memo stores.
    pub fn produce<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        self.settled.produce::<W>(reading, produce)
    }

    /// As [`PinnedSnapshot::get`].
    pub fn get<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.settled.get(id)
    }

    /// As [`PinnedSnapshot::row`].
    pub fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<Entity, E>,
    {
        self.settled.row(id)
    }

    /// As [`PinnedSnapshot::view`].
    pub fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        self.settled.view(id)
    }

    /// As [`PinnedSnapshot::exists`].
    pub fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<Entity, E>,
    {
        self.settled.exists(id)
    }

    /// As [`PinnedSnapshot::stamp`]: the stamp the settled head gives the
    /// row, a previewed write's included.
    pub fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.settled.stamp(id)
    }

    /// As [`PinnedSnapshot::aspect`].
    pub fn aspect<R: WorthAspect>(
        &self,
        entity: EntityRef<R::Of>,
    ) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<Record, R>,
    {
        self.settled.aspect(entity)
    }

    /// As [`PinnedSnapshot::produced`]: the output the preview settled,
    /// read from memory when it is a blob the preview stored.
    pub fn produced<W: WorthProducer, E: WorthEntity>(
        &self,
        entity: EntityRef<E>,
    ) -> Result<Option<W::Output>, Error>
    where
        P: Declares<Producer, W> + Declares<Entity, E>,
    {
        self.settled.produced::<W, E>(entity)
    }

    /// As [`PinnedSnapshot::project`].
    pub fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.settled.project(id)
    }

    /// As [`PinnedSnapshot::project_many`].
    pub fn project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.settled.project_many(refs)
    }

    /// As [`PinnedSnapshot::query`].
    pub fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.settled.query(query)
    }

    /// As [`PinnedSnapshot::query_after`].
    pub fn query_after<Q: WorthQuery>(
        &self,
        query: Q,
        cursor: &Cursor,
    ) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.settled.query_after(query, cursor)
    }

    /// As [`PinnedSnapshot::search`].
    pub fn search<I: WorthIndex>(
        &self,
        terms: &[&str],
        limit: usize,
    ) -> Result<Vec<Ranked<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        self.settled.search::<I>(terms, limit)
    }

    /// As [`PinnedSnapshot::probe`].
    pub fn probe<I: WorthIndex>(
        &self,
        probe: &IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        self.settled.probe::<I>(probe)
    }

    /// As [`PinnedSnapshot::neighbors`].
    pub fn neighbors<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        rows: usize,
    ) -> Result<Walk<R::To>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.settled.neighbors::<R>(from, rows)
    }

    /// As [`PinnedSnapshot::neighbors_in`].
    pub fn neighbors_in<R: WorthRelation>(
        &self,
        to: EntityRef<R::To>,
        rows: usize,
    ) -> Result<Walk<R::From>, Error>
    where
        P: Declares<Relation, R>,
    {
        self.settled.neighbors_in::<R>(to, rows)
    }

    /// As [`PinnedSnapshot::edge`].
    pub fn edge<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<bool, Error>
    where
        P: Declares<Relation, R>,
    {
        self.settled.edge::<R>(from, to)
    }

    /// As [`PinnedSnapshot::walk`].
    pub fn walk<R>(
        &self,
        from: EntityRef<R::From>,
        direction: WalkDirection,
        limit: WalkLimit,
    ) -> Result<Walk<R::From>, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
        P: Declares<Relation, R>,
    {
        self.settled.walk::<R>(from, direction, limit)
    }

    /// As [`PinnedSnapshot::reaches`].
    pub fn reaches<R>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::From>,
    ) -> Result<bool, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
        P: Declares<Relation, R>,
    {
        self.settled.reaches::<R>(from, to)
    }

    /// As [`PinnedSnapshot::open_blob`]: a blob the preview stored is read
    /// from memory, any other from the home.
    pub fn open_blob<E: WorthEntity + WorthRow, F: BlobSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Option<BlobReader>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.settled.open_blob(id, field)
    }
}
