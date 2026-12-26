//! Binding the closures that decide a program's host-bound rules for one
//! home, so each home of a program may carry its own runtime configuration.
use worth_query_decl::{
    Declares, Rule, RuleBinding, RuleChanges, Scope, ScopeRows, Violation, WorthBoundChangeRule,
    WorthBoundInvariant, WorthProgram,
};

use super::HomeBuilder;

impl<P: WorthProgram> HomeBuilder<P> {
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
        self.rules.bind(RuleBinding::changes::<R>(check));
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
        self.rules.bind(RuleBinding::invariant::<I>(check));
        self
    }
}
