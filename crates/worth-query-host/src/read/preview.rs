//! The settled head of an action or merge, readable only while its
//! `inspect` runs: [`PreviewSnapshot`].

use super::PinnedSnapshot;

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
/// # use worth_query_host::{Error, Home, LeaseState, PrincipalId, Reading, Session, SnapshotRead};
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
}
