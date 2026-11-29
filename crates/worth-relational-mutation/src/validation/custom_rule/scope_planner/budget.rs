//! Scope preparation borrows its original validation payer.
use super::super::{
    CustomInvariantInterruption, CustomInvariantLeaseBudget, CustomInvariantReadBudget,
};
use super::CustomInvariantScopePlanner;

impl CustomInvariantScopePlanner<'_> {
    /// Retains encoded preparation causes under the original validation meter.
    pub fn refusal_budget(&self) -> &dyn CustomInvariantLeaseBudget {
        &self.work
    }

    /// Lend the original payer while the rule mutably prepares its scope.
    pub fn with_refusal_budget<R>(
        &mut self,
        prepare: impl FnOnce(&mut Self, &dyn CustomInvariantLeaseBudget) -> R,
    ) -> R {
        let work = self.work.clone();
        prepare(self, &work)
    }

    /// Checks the original request without charging work or opening a scope.
    pub fn check_live(&self) -> Result<(), CustomInvariantInterruption> {
        crate::contracts::validation::custom_rule::interruption::check_live(self.execution)
    }

    pub fn read_budget(&self) -> CustomInvariantReadBudget<'_> {
        CustomInvariantReadBudget::new(self.execution, &self.work)
    }
}
