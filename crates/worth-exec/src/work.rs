//! A budgeted, cancellable unit of work and the operations that run under it.

use std::cell::Cell;

use crate::budget::{ChargedBytes, ExecutionBudget, ExecutionRequestPolicy, WorkLedger};
use crate::cancellation::CancellationToken;
use crate::Error;

/// Work a request runs: its thread policy, what it may still spend, what it
/// spent, and whether its requester cancelled it.
///
/// [`map_ordered`](Self::map_ordered), [`reduce`](Self::reduce) and
/// [`fork_join`](Self::fork_join) answer exactly what a serial run answers,
/// with the same ledger, under every [`ExecutionRequestPolicy`]. Parallel runs
/// are speculative: each result is settled in serial order, and a piece whose
/// charges a serial run could have refused differently runs again serially.
/// Closures must therefore be deterministic functions of their input and of
/// the answers their charges receive.
#[derive(Debug)]
pub struct Work {
    policy: ExecutionRequestPolicy,
    /// What this piece may spend: the request's ceilings less what was
    /// settled before it.
    allowance: ExecutionBudget,
    /// The request's budget, whose ceilings refusals name.
    budget: ExecutionBudget,
    cancellation: CancellationToken,
    ledger: Cell<WorkLedger>,
    refused: Cell<bool>,
}

impl Work {
    pub fn new(
        policy: ExecutionRequestPolicy,
        budget: ExecutionBudget,
        cancellation: CancellationToken,
    ) -> Self {
        Self {
            policy,
            allowance: budget,
            budget,
            cancellation,
            ledger: Cell::new(WorkLedger::default()),
            refused: Cell::new(false),
        }
    }

    pub fn policy(&self) -> ExecutionRequestPolicy {
        self.policy
    }

    /// The request's budget. Every piece of a request reads the same one,
    /// whatever earlier pieces spent, so a piece answers alike under every
    /// policy.
    pub fn budget(&self) -> ExecutionBudget {
        self.budget
    }

    /// What this work has spent, including every operation it settled.
    pub fn ledger(&self) -> WorkLedger {
        self.ledger.get()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// Refuses once the requester has cancelled.
    pub fn checkpoint(&self) -> Result<(), Error> {
        if self.is_cancelled() {
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    /// Accounts `units` of work and `bytes` of held memory, or refuses without
    /// accounting anything when either would pass the budget's ceiling.
    pub fn charge(&self, units: u64, bytes: ChargedBytes) -> Result<(), Error> {
        self.checkpoint()?;
        let next = self.ledger.get().plus(units, bytes);
        if !self.allowance.admits(next) {
            self.refused.set(true);
            return Err(self.ceiling_reached(next));
        }
        self.ledger.set(next);
        Ok(())
    }

    fn ceiling_reached(&self, next: WorkLedger) -> Error {
        match self.allowance.work_units() {
            Some(allowance) if next.work_units() > allowance => Error::WorkCeilingReached {
                ceiling: self.budget.work_units().unwrap_or(allowance),
            },
            _ => Error::ByteCeilingReached {
                ceiling: self.budget.charged_bytes().map_or(0, ChargedBytes::get),
            },
        }
    }

    /// What this work may still spend.
    pub(crate) fn remaining(&self) -> ExecutionBudget {
        self.allowance.after(self.ledger.get())
    }

    /// What children of this work are made from, shareable across threads.
    pub(crate) fn spawner(&self) -> Spawner {
        Spawner {
            budget: self.budget,
            cancellation: self.cancellation.clone(),
        }
    }

    /// Adds what settled pieces spent. They were admitted against
    /// [`remaining`](Self::remaining), so the sum stays within the budget.
    pub(crate) fn absorb(&self, spent: WorkLedger) {
        self.ledger.set(self.ledger.get().combined(spent));
    }
}

/// One piece run under its own child work.
pub(crate) struct Attempt<R, E> {
    pub(crate) result: Result<R, E>,
    pub(crate) spent: WorkLedger,
    pub(crate) refused: bool,
}

impl<R, E> Attempt<R, E> {
    /// Whether a serial run with `allowance` would have answered every charge
    /// of this attempt the same way.
    pub(crate) fn holds_under(&self, allowance: ExecutionBudget) -> bool {
        !self.refused && allowance.admits(self.spent)
    }
}

/// Makes child work on any thread: the request's budget and cancellation.
#[derive(Clone, Debug)]
pub(crate) struct Spawner {
    budget: ExecutionBudget,
    cancellation: CancellationToken,
}

impl Spawner {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// Runs `piece` under a child of `policy` that may spend `allowance`.
    pub(crate) fn attempt<R, E>(
        &self,
        policy: ExecutionRequestPolicy,
        allowance: ExecutionBudget,
        piece: impl FnOnce(&Work) -> Result<R, E>,
    ) -> Attempt<R, E> {
        let child = Work {
            policy,
            allowance,
            budget: self.budget,
            cancellation: self.cancellation.clone(),
            ledger: Cell::new(WorkLedger::default()),
            refused: Cell::new(false),
        };
        let result = piece(&child);
        Attempt {
            result,
            spent: child.ledger.get(),
            refused: child.refused.get(),
        }
    }
}
