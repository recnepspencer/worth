A borrowed read of a single snapshot. During [selection](crate::Shown::select)
it shows the offered commit for comparing alternatives at the display sample.

For writes it shows the settled head lent by [`Session::preview`](crate::Session::preview)
or [`ConflictReview::with_candidate`](crate::ConflictReview::with_candidate) for
the call alone. That head was never published: it reads as a
[`PinnedSnapshot`] does, yet it is no snapshot of the home. It cannot be
cloned, kept or returned.

Its reads are those of a pinned snapshot via [`SnapshotRead`](crate::SnapshotRead):

```
# use worth_query_decl::*;
# use worth_query_host::{Draft, Error, Run, Session, SnapshotRead};
# #[derive(WorthEntity)] #[worth(name = "tag.tag")] pub struct Tag { pub code: i64 }
# #[worth_query_host::action(name = "tag.mark", subject = tag, writes(Tag))]
# pub fn mark(_d: &mut Draft<'_, Tags, Mark>, tag: EntityRef<Tag>) -> Result<(), Error> { Ok(()) }
# worth_program! {
#     pub struct Tags; name: "tag.program", declare: [Tag, Mark],
#     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
# }
fn code(session: &Session<Tags>, tag: EntityRef<Tag>) -> Result<Option<i64>, Error> {
    session.preview(Run::fresh(Mark { tag }), |(), seen| {
        Ok(seen.field(tag, Tag::CODE)?.present())
    })
}
```

But it never outlives `inspect`:

```compile_fail
# use worth_query_decl::*;
# use worth_query_host::{Draft, Error, Run, Session};
# #[derive(WorthEntity)] #[worth(name = "tag.tag")] pub struct Tag { pub code: i64 }
# #[worth_query_host::action(name = "tag.mark", subject = tag, writes(Tag))]
# pub fn mark(_d: &mut Draft<'_, Tags, Mark>, tag: EntityRef<Tag>) -> Result<(), Error> { Ok(()) }
# worth_program! {
#     pub struct Tags; name: "tag.program", declare: [Tag, Mark],
#     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
# }
fn kept(session: &Session<Tags>, tag: EntityRef<Tag>) {
    let _ = session.preview(Run::fresh(Mark { tag }), |(), seen| Ok(seen));
}
```

is never cloned out of it:

```compile_fail,E0599
# use worth_query_decl::*;
# use worth_query_host::{Draft, Error, PreviewSnapshot, Run, Session};
# #[derive(WorthEntity)] #[worth(name = "tag.tag")] pub struct Tag { pub code: i64 }
# #[worth_query_host::action(name = "tag.mark", subject = tag, writes(Tag))]
# pub fn mark(_d: &mut Draft<'_, Tags, Mark>, tag: EntityRef<Tag>) -> Result<(), Error> { Ok(()) }
# worth_program! {
#     pub struct Tags; name: "tag.program", declare: [Tag, Mark],
#     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
# }
fn cloned(session: &Session<Tags>, tag: EntityRef<Tag>) {
    let _ = session.preview(Run::fresh(Mark { tag }), |(), seen| {
        Ok(PreviewSnapshot::clone(seen))
    });
}
```

and exposes no write or commit doors:

```compile_fail,E0599
# use worth_query_decl::*;
# use worth_query_host::{Draft, Error, Run, Session};
# #[derive(WorthEntity)] #[worth(name = "tag.tag")] pub struct Tag { pub code: i64 }
# #[worth_query_host::action(name = "tag.mark", subject = tag, writes(Tag))]
# pub fn mark(_d: &mut Draft<'_, Tags, Mark>, tag: EntityRef<Tag>) -> Result<(), Error> { Ok(()) }
# worth_program! {
#     pub struct Tags; name: "tag.program", declare: [Tag, Mark],
#     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
# }
fn mutated(session: &Session<Tags>, tag: EntityRef<Tag>) {
    let _ = session.preview(Run::fresh(Mark { tag }), |(), seen| {
        seen.set(tag, Tag::CODE, 1)
    });
}
```
