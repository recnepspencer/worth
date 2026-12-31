Binds `check` as how this home decides host-bound changed-row rule
`R` on every commit, merge, cherry-pick and revert, exactly as a
declared [`RuleDecl::changes`](worth_query_decl::lowering::RuleDecl::changes)
check is decided. Binding `R` twice refuses the open.

```
# use worth_query_decl::*;
# #[derive(WorthEntity)] #[worth(name = "tag.tag")] pub struct Tag { pub code: i64 }
pub struct Allowed;
impl WorthBoundChangeRule for Allowed {
    const NAME: &'static str = "tag.allowed";
    const WATCH: &'static [Watch] = &[Watch::rows::<Tag>()];
}
impl WorthRule for Allowed {
    const RULE: RuleDecl = RuleDecl::bound_changes::<Allowed>();
}
worth_program! {
    pub struct Tags; name: "tag.program", entities: [Tag], rules: [Allowed],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
fn bind(builder: worth_query_host::HomeBuilder<Tags>, allowed: Vec<i64>) {
    let _ = builder.bind_changes::<Allowed>(move |changes| {
        for tag in changes.changed::<Tag>()? {
            if tag.after.is_some_and(|tag| !allowed.contains(&tag.code)) {
                return Err(Violation::new("tag code is not allowed here"));
            }
        }
        Ok(())
    });
}
```

Only a host-bound rule the program declares binds:

```compile_fail
# use worth_query_decl::*;
# #[derive(WorthEntity)] #[worth(name = "tag.tag")] pub struct Tag { pub code: i64 }
pub struct Allowed;
impl WorthBoundChangeRule for Allowed {
    const NAME: &'static str = "tag.allowed";
    const WATCH: &'static [Watch] = &[Watch::rows::<Tag>()];
}
impl WorthRule for Allowed {
    const RULE: RuleDecl = RuleDecl::bound_changes::<Allowed>();
}
worth_program! {
    pub struct Tags; name: "tag.program", entities: [Tag],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
fn bind(builder: worth_query_host::HomeBuilder<Tags>) {
    let _ = builder.bind_changes::<Allowed>(|_| Ok(()));
}
```

Nor does a declaration the program lists as anything but a rule,
even one shaped as a host-bound rule:

```compile_fail
# use worth_query_decl::*;
# #[derive(WorthEntity)] #[worth(name = "tag.tag")] pub struct Tag { pub code: i64 }
impl WorthBoundChangeRule for Tag {
    const NAME: &'static str = "tag.allowed";
    const WATCH: &'static [Watch] = &[Watch::rows::<Tag>()];
}
worth_program! {
    pub struct Tags; name: "tag.program", entities: [Tag],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
fn bind(builder: worth_query_host::HomeBuilder<Tags>) {
    let _ = builder.bind_changes::<Tag>(|_| Ok(()));
}
```
