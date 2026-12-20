//! The settled head of a previewed action, readable only while its
//! `inspect` runs: [`PreviewSnapshot`].

use worth_id::Stamp;
use worth_query_decl::{
    AllOpen, BlobSlot, Declares, Entity, EntityRef, FieldRef, Index, Producer, Query, Record,
    Relation, WorthAspect, WorthEntity, WorthIndex, WorthProducer, WorthProjection, WorthQuery,
    WorthRelation, WorthRow,
};
use worth_relational::{WalkDirection, WalkLimit};
use worth_store::BlobReader;

use super::{PinnedSnapshot, Walk};
use crate::disclose::{DisclosedEntity, IndexProbe};
use crate::query::{Cursor, QueryPage, Ranked};
use crate::Error;

/// The head a previewed action would settle, as its actor would observe
/// it once committed, lent to
/// [`Session::preview_act`](crate::Session::preview_act)'s `inspect` for
/// the call alone. That head was never published: it reads as a
/// [`PinnedSnapshot`] does, yet it is no snapshot of the home. It cannot be
/// cloned, kept or returned, has no lease, memo or computed read, and
/// never reaches [`Home::produce_persisted`](crate::Home::produce_persisted).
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
///         Ok(seen.row(tag)?.code)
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
/// fn kept(session: &Session<Tags>, tag: EntityRef<Tag>) {
///     let _ = session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| Ok(seen));
/// }
/// ```
///
/// is never cloned out of it:
///
/// ```compile_fail
/// # use worth_query_decl::*;
/// # use worth_query_host::{Error, Home, PreviewSnapshot, Reading, Session};
/// # #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
/// # #[derive(WorthProducer)]
/// # #[worth(producer = "tag.count", evaluation = fresh, output = i64, reads(Tag))]
/// # pub struct Count;
/// # #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
/// # worth_program! {
/// #     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
/// #     producers: [Count], authorization: BranchAuthorization::all_from(RebacPolicy::new()),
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
/// # use worth_query_host::{Error, PrincipalId, Session};
/// # #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
/// # #[derive(WorthProducer)]
/// # #[worth(producer = "tag.count", evaluation = fresh, output = i64, reads(Tag))]
/// # pub struct Count;
/// # #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
/// # worth_program! {
/// #     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
/// #     producers: [Count], authorization: BranchAuthorization::all_from(RebacPolicy::new()),
/// # }
/// fn leased(session: &Session<Tags>, tag: EntityRef<Tag>, subject: PrincipalId) {
///     let _ = session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| {
///         seen.lease(subject)
///     });
/// }
/// ```
pub struct PreviewSnapshot<'a, P> {
    settled: &'a PinnedSnapshot<P>,
}

impl<'a, P> PreviewSnapshot<'a, P> {
    pub(crate) fn lend(settled: &'a PinnedSnapshot<P>) -> Self {
        Self { settled }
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
