A borrowed read of a single snapshot. During [selection](crate::Shown::select)
it shows the offered commit for comparing alternatives at the display sample.

For writes it shows the settled head lent by [`Session::preview_act`](crate::Session::preview_act)
or [`MergeReview::with_candidate`](crate::MergeReview::with_candidate) for
the call alone. That head was never published: it reads as a
[`PinnedSnapshot`] does, yet it is no snapshot of the home. It cannot be
cloned, kept or returned. It has no lease and cannot be handed to
[`Home::produce_persisted`](crate::Home::produce_persisted). Once the head
lands, though, `produce_persisted` saves what the same reading computed here
instead of computing it again, for each answer whose reads still stand.

Its reads are those of a pinned snapshot:

```
# use worth_query_decl::*;
# use worth_query_host::{Error, Home, JobContext, LeaseState, PrincipalId, Reading, Session, SnapshotRead};
# #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
# #[derive(WorthProducer)]
# #[worth(producer = "tag.count", evaluation = fresh, output = i64, reads(Tag::CODE))]
# pub struct Count;
# #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
# worth_program! {
#     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
#     producers: [Count], authorization: BranchAuthorization::all_from(RebacPolicy::new()),
# }
fn code(session: &Session<Tags>, tag: EntityRef<Tag>) -> Result<i64, Error> {
    session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| {
        let rows = [tag.id()];
        seen.with_job(|job| {
            Ok(job.produce::<Count>(Reading::for_rows(b"", &rows), |c, _| Ok(c.row(tag)?.code))?)
        })
    })
}
fn persisted(home: &Home<Tags>, job: &JobContext<'_, Tags>) -> Result<i64, Error> {
    Ok(home.produce_persisted::<Count>(job, Reading::whole_tables(b""), |_, _| Ok(0))?)
}
fn leased(session: &Session<Tags>, subject: PrincipalId) -> Result<Option<LeaseState>, Error> {
    session.pin()?.lease(subject)
}
```

But it never outlives `inspect`:

```compile_fail
# use worth_query_decl::*;
# use worth_query_host::Session;
# #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
# #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
# worth_program! {
#     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
#     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
# }
fn kept(session: &Session<Tags>, tag: EntityRef<Tag>) {
    let _ = session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| Ok(seen));
}
```

is never cloned out of it:

```compile_fail
# use worth_query_decl::*;
# use worth_query_host::{PreviewSnapshot, Session};
# #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
# #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
# worth_program! {
#     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
#     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
# }
fn cloned(session: &Session<Tags>, tag: EntityRef<Tag>) {
    let _ = session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| {
        Ok(PreviewSnapshot::clone(seen))
    });
}
```

and never persists a reading:

```compile_fail
# use worth_query_decl::*;
# use worth_query_host::{Error, Home, Reading, Session};
# #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
# #[derive(WorthProducer)]
# #[worth(producer = "tag.count", evaluation = fresh, output = i64, reads(Tag::CODE))]
# pub struct Count;
# #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
# worth_program! {
#     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
#     producers: [Count], authorization: BranchAuthorization::all_from(RebacPolicy::new()),
# }
fn persisted(home: &Home<Tags>, session: &Session<Tags>, tag: EntityRef<Tag>) {
    let _ = session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| {
        seen.with_job(|job| {
            Ok(home.produce_persisted::<Count>(job, Reading::whole_tables(b""), |_, _| Ok(0))?)
        })
    });
}
```

nor reads the live Home lease state a pinned snapshot can:

```compile_fail
# use worth_query_decl::*;
# use worth_query_host::{PrincipalId, Session};
# #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
# #[derive(WorthAction)] #[worth(action = "tag.mark", writes(Tag))] pub struct Mark {}
# worth_program! {
#     pub struct Tags; name: "tag.program", entities: [Tag], actions: [Mark],
#     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
# }
fn leased(session: &Session<Tags>, tag: EntityRef<Tag>, subject: PrincipalId) {
    let _ = session.preview_act::<Mark, _, _>(tag.id(), None, |_| Ok(()), |(), seen| {
        seen.lease(subject)
    });
}
```
