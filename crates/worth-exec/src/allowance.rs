//! What a piece of work may still spend, kept apart from the static
//! ceilings its refusals name.

use crate::budget::{ExecutionBudget, Passed};
use crate::ledger::{ChargedBytes, WorkLedger};

/// A nested scope's ceilings: the enclosing scope's narrowed by the scope's
/// own, fixed when the scope opens. Every piece of the scope reads the same
/// ones whatever its siblings spent, so they are what
/// [`Work::budget`](crate::Work::budget) reports and refusals name. Only
/// opening a scope makes one; a [`RemainingBalance`] never becomes one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StaticCeiling(ExecutionBudget);

impl StaticCeiling {
    pub(crate) fn get(self) -> ExecutionBudget {
        self.0
    }

    /// Opens a scope bounded by `ceilings` inside one with ceilings `outer`
    /// and balance `left`, both absent outside every scope: the new scope's
    /// static ceilings, and the balance its first piece may spend.
    pub(crate) fn open(
        outer: Option<Self>,
        left: Option<RemainingBalance>,
        ceilings: ExecutionBudget,
    ) -> (Self, RemainingBalance) {
        let outer = outer.map_or(crate::unbounded_budget(), Self::get);
        let left = left.map_or(crate::unbounded_budget(), |left| left.0);
        let (scope, left) = outer.open_scope(left, ceilings);
        (Self(scope), RemainingBalance(left))
    }
}

/// What is left to spend under some ceilings once what was settled before
/// is taken off. It shrinks with every settlement and differs between
/// pieces, so it decides admission but never names a ceiling.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RemainingBalance(ExecutionBudget);

impl RemainingBalance {
    /// The whole of `budget`, before anything was spent.
    fn whole(budget: ExecutionBudget) -> Self {
        Self(budget)
    }

    /// What is left after `spent`.
    pub(crate) fn after(self, spent: WorkLedger) -> Self {
        Self(self.0.after(spent))
    }

    /// Whether `spent` fits.
    pub(crate) fn admits(self, spent: WorkLedger) -> bool {
        self.0.admits(spent)
    }

    /// The ceiling `units` and `bytes` more on top of `held` would pass.
    pub(crate) fn passed(
        self,
        held: WorkLedger,
        units: u64,
        bytes: ChargedBytes,
    ) -> Option<Passed> {
        self.0.passed(held, units, bytes)
    }
}

/// What a piece may spend: the request's balance, and the nested scope's
/// when it runs in one, each less what was settled before it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Allowance {
    pub(crate) request: RemainingBalance,
    pub(crate) nested: Option<RemainingBalance>,
}

impl Allowance {
    pub(crate) fn request(budget: ExecutionBudget) -> Self {
        Self {
            request: RemainingBalance::whole(budget),
            nested: None,
        }
    }

    /// What is left after `spent`.
    pub(crate) fn after(self, spent: WorkLedger) -> Self {
        Self {
            request: self.request.after(spent),
            nested: self.nested.map(|nested| nested.after(spent)),
        }
    }

    pub(crate) fn balance(self) -> ExecutionBudget {
        self.nested
            .map_or(self.request.0, |scope| self.request.0.narrow(scope.0))
    }

    /// Whether `spent` fits every balance.
    pub(crate) fn admits(self, spent: WorkLedger) -> bool {
        self.request.admits(spent) && self.nested.is_none_or(|nested| nested.admits(spent))
    }

    /// Whether `more` fits every balance on top of `held`, decided on the
    /// exact sums: what [`admits`](Self::admits) answers for `more` against
    /// what `held` leaves, while `held` itself fits.
    pub(crate) fn admits_more(self, held: WorkLedger, more: WorkLedger) -> bool {
        let fits = |balance: RemainingBalance| {
            balance
                .passed(held, more.work_units(), more.charged_bytes())
                .is_none()
        };
        fits(self.request) && self.nested.is_none_or(fits)
    }
}
