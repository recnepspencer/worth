Binds `check` as how this home checks each scope of host-bound
invariant `I`, over rows read exactly as a declared
[`WorthInvariant`](worth_query_decl::WorthInvariant)'s are. Binding
`I` twice refuses the open.

A rule that decides by its own declared check takes no binding:

```compile_fail
# use worth_query_decl::*;
# #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
pub struct Positive;
impl WorthInvariant for Positive {
    const NAME: &'static str = "tag.positive";
    type Entity = Tag;
    fn prepare_scope(changed: ChangedKey<'_, Tag>) -> Scope<Tag> {
        Scope::row(changed.entity())
    }
    fn check(_: &Scope<Tag>, _: ScopeRows<'_, Tag>) -> Result<(), Violation> {
        Ok(())
    }
}
worth_program! {
    pub struct Tags; name: "tag.program", entities: [Tag], rules: [Positive],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
fn bind(builder: worth_query_host::HomeBuilder<Tags>) {
    let _ = builder.bind_invariant::<Positive>(|_, _| Ok(()));
}
```
