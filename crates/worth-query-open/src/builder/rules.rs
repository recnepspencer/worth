//! Binding the closures that decide a program's host-bound rules for one
//! home, so each home of a program may carry its own runtime configuration.
use worth_query_decl::lowering::{
    Declares, Rule, RuleBinding, RuleChanges, WorthBoundChangeRule, WorthBoundInvariant,
};
use worth_query_decl::{Scope, ScopeRows, Violation};

registrations! {
    #[doc = include_str!("bind_changes.md")]
    #[must_use]
    pub fn bind_changes<R>(
        mut self,
        check: impl Fn(&RuleChanges<'_>) -> Result<(), Violation> + Send + Sync + 'static,
    ) -> Self
    where
        R: WorthBoundChangeRule,
        P: Declares<Rule, R>,
    {
        self.bindings()
            .settlement
            .bind(RuleBinding::changes::<R>(check));
        self
    }

    #[doc = include_str!("bind_invariant.md")]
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
        self.bindings()
            .settlement
            .bind(RuleBinding::invariant::<I>(check));
        self
    }
}
