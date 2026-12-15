//! Binding the closures that decide a program's host-bound rules for one
//! home, so each home of a program may carry its own runtime configuration.
use worth_query_decl::{
    Declares, Rule, RuleBinding, RuleChanges, Scope, ScopeRows, Violation, WorthBoundChangeRule,
    WorthBoundInvariant, WorthProgram,
};

use super::HomeBuilder;

impl<P: WorthProgram> HomeBuilder<P> {
    /// Binds `check` as how this home decides host-bound changed-row rule
    /// `R` on every commit, merge, cherry-pick and revert, exactly as a
    /// declared [`RuleDecl::changes`](worth_query_decl::RuleDecl::changes)
    /// check is decided. Binding `R` twice refuses the open.
    ///
    /// ```
    /// # use worth_query_decl::*;
    /// # #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
    /// pub struct Allowed;
    /// impl WorthBoundChangeRule for Allowed {
    ///     const NAME: &'static str = "tag.allowed";
    ///     const WATCH: &'static [Watch] = &[Watch::rows::<Tag>()];
    /// }
    /// impl WorthRule for Allowed {
    ///     const RULE: RuleDecl = RuleDecl::bound_changes::<Allowed>();
    /// }
    /// worth_program! {
    ///     pub struct Tags; name: "tag.program", entities: [Tag], rules: [Allowed],
    ///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    /// }
    /// fn bind(builder: worth_query_host::HomeBuilder<Tags>, allowed: Vec<i64>) {
    ///     let _ = builder.bind_changes::<Allowed>(move |changes| {
    ///         for tag in changes.changed::<Tag>()? {
    ///             if tag.after.is_some_and(|tag| !allowed.contains(&tag.code)) {
    ///                 return Err(Violation::new("tag code is not allowed here"));
    ///             }
    ///         }
    ///         Ok(())
    ///     });
    /// }
    /// ```
    ///
    /// Only a host-bound rule the program declares binds:
    ///
    /// ```compile_fail
    /// # use worth_query_decl::*;
    /// # #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
    /// pub struct Allowed;
    /// impl WorthBoundChangeRule for Allowed {
    ///     const NAME: &'static str = "tag.allowed";
    ///     const WATCH: &'static [Watch] = &[Watch::rows::<Tag>()];
    /// }
    /// impl WorthRule for Allowed {
    ///     const RULE: RuleDecl = RuleDecl::bound_changes::<Allowed>();
    /// }
    /// worth_program! {
    ///     pub struct Tags; name: "tag.program", entities: [Tag],
    ///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    /// }
    /// fn bind(builder: worth_query_host::HomeBuilder<Tags>) {
    ///     let _ = builder.bind_changes::<Allowed>(|_| Ok(()));
    /// }
    /// ```
    ///
    /// Nor does a declaration the program lists as anything but a rule,
    /// even one shaped as a host-bound rule:
    ///
    /// ```compile_fail
    /// # use worth_query_decl::*;
    /// # #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
    /// impl WorthBoundChangeRule for Tag {
    ///     const NAME: &'static str = "tag.allowed";
    ///     const WATCH: &'static [Watch] = &[Watch::rows::<Tag>()];
    /// }
    /// worth_program! {
    ///     pub struct Tags; name: "tag.program", entities: [Tag],
    ///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    /// }
    /// fn bind(builder: worth_query_host::HomeBuilder<Tags>) {
    ///     let _ = builder.bind_changes::<Tag>(|_| Ok(()));
    /// }
    /// ```
    #[must_use]
    pub fn bind_changes<R>(
        mut self,
        check: impl Fn(&RuleChanges<'_>) -> Result<(), Violation> + Send + Sync + 'static,
    ) -> Self
    where
        R: WorthBoundChangeRule,
        P: Declares<Rule, R>,
    {
        self.rules.bind(RuleBinding::changes::<R>(check));
        self
    }

    /// Binds `check` as how this home checks each scope of host-bound
    /// invariant `I`, over rows read exactly as a declared
    /// [`WorthInvariant`](worth_query_decl::WorthInvariant)'s are. Binding
    /// `I` twice refuses the open.
    ///
    /// A rule that decides by its own declared check takes no binding:
    ///
    /// ```compile_fail
    /// # use worth_query_decl::*;
    /// # #[derive(WorthSchema)] #[worth(entity = "tag.tag")] pub struct Tag { pub code: i64 }
    /// pub struct Positive;
    /// impl WorthInvariant for Positive {
    ///     const NAME: &'static str = "tag.positive";
    ///     type Entity = Tag;
    ///     fn prepare_scope(changed: ChangedKey<'_, Tag>) -> Scope<Tag> {
    ///         Scope::row(changed.entity())
    ///     }
    ///     fn check(_: &Scope<Tag>, _: ScopeRows<'_, Tag>) -> Result<(), Violation> {
    ///         Ok(())
    ///     }
    /// }
    /// worth_program! {
    ///     pub struct Tags; name: "tag.program", entities: [Tag], rules: [Positive],
    ///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    /// }
    /// fn bind(builder: worth_query_host::HomeBuilder<Tags>) {
    ///     let _ = builder.bind_invariant::<Positive>(|_, _| Ok(()));
    /// }
    /// ```
    #[must_use]
    pub fn bind_invariant<I>(
        mut self,
        check: impl Fn(&Scope<I::Entity>, ScopeRows<'_, I::Entity>) -> Result<(), Violation>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        I: WorthBoundInvariant,
        P: Declares<Rule, I>,
    {
        self.rules.bind(RuleBinding::invariant::<I>(check));
        self
    }
}
