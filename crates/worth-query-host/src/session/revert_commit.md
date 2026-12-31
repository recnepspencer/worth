Commit the inverse relative to the first parent when no decisions are needed.
For conflicts, open a unified [`ConflictReview`](crate::ConflictReview) with
[`ReviewTarget::Revert`](crate::ReviewTarget::Revert) and resolve each conflict.

```
# use worth_query_decl::WorthProgram;
# use worth_query_host::{CommitId, Error, LandingOutcome, ReviewTarget, Session, Side};
fn restore<P: WorthProgram>(s: &Session<P>, id: CommitId) -> Result<Option<LandingOutcome<P>>, Error> {
    let b = s.branches();
    let mut review = b.review(ReviewTarget::Revert(id))?;
    let [field] = review.conflicts() else { return Ok(None) };
    let field = field.clone();
    review.resolve(&field, Side::Source)?;
    if !review.conflicts().is_empty() { return Ok(None) }
    review.with_candidate(|_candidate| Ok(()))?;
    review.commit(None, None).map(Some)
}
```

Shared writable and delete-protected branches admit direct revert subject
to grants and gates. A direct-write ban or approval policy allows inspection
but refuses landing with `DirectWriteForbidden`. Review on a writable branch
and use the normal approved merge.
