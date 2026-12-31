Binds `check` as how this home checks each scope of host-bound
invariant `I`, over rows read exactly as a declared
`#[worth_query_decl::invariant]`'s are. Binding `I` twice refuses the open.

A rule that decides by its own declared check takes no binding:

```compile_fail
# use worth_query_decl::*;
# #[derive(WorthEntity)] #[worth(name = "tag.tag")] pub struct Tag { pub code: i64 }
#[worth_query_decl::invariant(name = "tag.positive", on = Tag, as = Positive)]
pub fn positive(_: ScopeRows<'_, Tag>) -> Result<(), Violation> {
    Ok(())
}
worth_program! {
    pub struct Tags; name: "tag.program", declare: [Tag, Positive],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
fn bind(builder: worth_query_open::HomeBuilder<Tags>) {
    let _ = builder.bind_invariant::<Positive>(|_, _| Ok(()));
}
```
