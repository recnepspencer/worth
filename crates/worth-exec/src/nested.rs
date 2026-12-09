//! Nested scopes: a narrower budget whose exhaustion stops only the scope.

use crate::budget::{ChargedBytes, ExecutionBudget};
use crate::error::NestedBudgetStop;
use crate::ledger::WorkLedger;
use crate::work::{Allowance, Work};
use crate::Error;

impl Work {
    /// Runs `piece` in a nested scope that may spend at most `ceilings`, on
    /// top of everything this work may still spend, and settles what it
    /// spent into this work.
    ///
    /// A charge passing one of the scope's own ceilings refuses with
    /// [`Error::NestedBudgetExceeded`] and leaves the request alone: its
    /// token is not cancelled, its budget is charged only what the scope
    /// actually spent, and this work may go on, for instance with a cheaper
    /// plan. A charge passing the request's ceilings still refuses as the
    /// request's. Scopes nest: an inner scope is bounded by what the outer
    /// one has left too.
    pub fn nested<R, E, F>(&self, ceilings: ExecutionBudget, piece: F) -> Result<R, E>
    where
        E: From<Error>,
        F: FnOnce(&Work) -> Result<R, E>,
    {
        self.checkpoint()?;
        let allowance = self.remaining();
        let scope = allowance
            .nested
            .map_or(ceilings, |outer| outer.narrow(ceilings));
        let scoped = Allowance {
            nested: Some(scope),
            ..allowance
        };
        let attempt = self
            .spawner()
            .within(scope)
            .attempt(self.policy(), scoped, piece);
        let (result, spent) = self.adopt(attempt);
        self.absorb(spent);
        result
    }

    /// The nested ceiling `next` would pass, named by the scope's ceilings.
    pub(crate) fn nested_refusal(&self, next: WorkLedger) -> Option<NestedBudgetStop> {
        let left = self.nested_allowance()?;
        if left.admits(next) {
            return None;
        }
        let ceilings = self.nested_ceilings().unwrap_or(left);
        Some(match left.work_units() {
            Some(units) if next.work_units() > units => NestedBudgetStop::WorkCeilingReached {
                ceiling: ceilings.work_units().unwrap_or(units),
            },
            _ => NestedBudgetStop::ByteCeilingReached {
                ceiling: ceilings.charged_bytes().map_or(0, ChargedBytes::get),
            },
        })
    }
}
