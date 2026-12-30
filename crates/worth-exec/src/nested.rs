//! Nested scopes: a narrower budget whose exhaustion stops only the scope.

use crate::allowance::{Allowance, StaticCeiling};
use crate::budget::{ExecutionBudget, Passed};
use crate::error::NestedBudgetStop;
use crate::ledger::{ChargedBytes, WorkLedger};
use crate::work::Work;
use crate::Error;

impl Work {
    /// Runs `piece` in a nested scope that may spend at most `ceilings`, on
    /// top of everything this work may still spend, and settles what it
    /// spent into this work. If the callback also charges this work directly,
    /// those charges stand. The scope's debit must still fit in full when it
    /// returns, or settlement refuses it without a partial debit.
    ///
    /// A charge passing one of the scope's own ceilings refuses with
    /// [`Error::NestedBudgetExceeded`] and leaves the request alone: its
    /// token is not cancelled, its budget is charged only what the scope
    /// actually spent, and this work may go on, for instance with a cheaper
    /// plan. A charge passing the request's ceilings still refuses as the
    /// request's. Scopes nest: an inner scope is bounded by what the outer
    /// one has left too, and its ceilings, which [`budget`](Self::budget)
    /// reports and refusals name, are the outer scope's narrowed by
    /// `ceilings`, whatever earlier pieces spent.
    pub fn nested<R, E, F>(&self, ceilings: ExecutionBudget, piece: F) -> Result<R, E>
    where
        E: From<Error>,
        F: FnOnce(&Work) -> Result<R, E>,
    {
        self.checkpoint()?;
        // The scope's ceilings are static, like the request's budget, so a
        // piece reads the same ones under every policy; only its balance
        // shrinks by what was settled before it.
        let allowance = self.remaining();
        let (scope, left) = StaticCeiling::open(self.nested_ceilings(), allowance.nested, ceilings);
        let scoped = Allowance {
            nested: Some(left),
            ..allowance
        };
        let attempt = self.nested_child(scope, scoped).run_piece(piece);
        let _scope = self.events.open(crate::work::Event::Scope(ceilings));
        self.events.append(attempt.cost.as_ref());
        self.adopt(attempt, &mut 0, None)
    }

    /// The nested ceiling a charge of `units` and `bytes` on top of `held`
    /// would pass, named by the scope's static ceilings.
    pub(crate) fn nested_refusal(
        &self,
        held: WorkLedger,
        units: u64,
        bytes: ChargedBytes,
    ) -> Option<NestedBudgetStop> {
        let passed = self.nested_allowance()?.passed(held, units, bytes)?;
        let ceilings = self
            .nested_ceilings()
            .map_or(crate::unbounded_budget(), StaticCeiling::get);
        Some(match passed {
            Passed::Work => NestedBudgetStop::WorkCeilingReached {
                ceiling: ceilings.work_units().unwrap_or(0),
            },
            Passed::Bytes => NestedBudgetStop::ByteCeilingReached {
                ceiling: ceilings.charged_bytes().map_or(0, ChargedBytes::get),
            },
        })
    }
}
