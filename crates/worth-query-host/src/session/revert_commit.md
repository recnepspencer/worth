Commit the inverse relative to the first parent when no decisions are needed.
For conflicts, inspect **current**, **selected** and **before** in order.

```
# use worth_query_decl::WorthProgram;
# use worth_query_host::{Session, CommitId, Receipt, Error, RevertSide};
fn restore<P: WorthProgram>(s: &Session<P>, id: CommitId) -> Result<Option<Receipt>, Error> {
    let b = s.branches();
    let review = b.review_revert(id)?;
    review.inspect_sides(|current, selected, before| {
        // Read the same subject in all three snapshots here.
        Ok(())
    })?;
    let [field] = review.field_conflicts() else { return Ok(None) };
    let resolved = review.choose(field, RevertSide::RestoreBefore)?;
    if !resolved.conflicts().is_empty() { return Ok(None) }
    let (shown, ()) = resolved.inspect(|candidate| Ok(()))?;
    b.land_revert(shown).map(Some)
}
```

Shared writable and delete-protected branches admit direct revert subject
to grants and gates. A direct-write ban or approval policy allows inspection
but refuses landing with `DirectWriteForbidden`. Review on a writable branch
and use the normal approved merge.
