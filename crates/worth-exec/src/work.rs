//! A budgeted, cancellable unit of work and the operations that run under it.

use std::cell::Cell;
use std::sync::Arc;

use crate::budget::{ChargedBytes, ExecutionBudget, ExecutionRequestPolicy};
use crate::cancellation::CancellationToken;
use crate::lease::WorkerLease;
use crate::ledger::WorkLedger;
use crate::Error;

/// Work a request runs: its thread policy, what it may still spend, what it
/// spent, and whether its requester stopped it.
///
/// [`map_ordered`](Self::map_ordered), [`reduce`](Self::reduce) and
/// [`fork_join`](Self::fork_join) answer exactly what a serial run answers,
/// with the same ledger, under every [`ExecutionRequestPolicy`]. Parallel runs
/// are speculative: each result is settled in serial order, and a piece whose
/// charges a serial run could have refused differently runs again serially.
/// Closures must therefore be deterministic functions of their input and of
/// the answers their charges receive.
///
/// A stop that ends the request (cancellation or timeout) is latched by the
/// work that observes it. A piece that observed one answers that stop once
/// it returns, whatever it returned, so a callback that swallows the stop
/// cannot pass off a partial result or a domain refusal as its answer.
#[derive(Debug)]
pub struct Work {
    policy: ExecutionRequestPolicy,
    /// What this piece may spend: the request's ceilings, and those of the
    /// nested scope it runs in, less what was settled before it.
    allowance: Allowance,
    /// The request's budget, whose ceilings refusals name.
    budget: ExecutionBudget,
    /// The ceilings of the nested scope this piece runs in, if any.
    nested: Option<ExecutionBudget>,
    cancellation: CancellationToken,
    lease: Arc<WorkerLease>,
    ledger: Cell<WorkLedger>,
    refused: Cell<bool>,
    stopped: Cell<Option<Error>>,
}

impl Work {
    pub fn new(
        policy: ExecutionRequestPolicy,
        budget: ExecutionBudget,
        cancellation: CancellationToken,
    ) -> Self {
        let lease = Arc::new(WorkerLease::new(policy.max_workers().get()));
        let spawner = Spawner {
            budget,
            nested: None,
            cancellation,
            lease,
        };
        spawner.child(policy, Allowance::request(budget))
    }

    pub fn policy(&self) -> ExecutionRequestPolicy {
        self.policy
    }

    /// The request's budget, narrowed by the nested scope the work runs in.
    /// Every piece of a scope reads the same one, whatever earlier pieces
    /// spent, so a piece answers alike under every policy.
    pub fn budget(&self) -> ExecutionBudget {
        self.nested
            .map_or(self.budget, |nested| self.budget.narrow(nested))
    }

    /// What this work has spent, including every operation it settled.
    pub fn ledger(&self) -> WorkLedger {
        self.ledger.get()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// Refuses once the requester has stopped the request, latching the
    /// stop so the work answers it from then on.
    pub fn checkpoint(&self) -> Result<(), Error> {
        self.check_stop()?;
        match self.cancellation.stopped() {
            Some(stop) => Err(self.latch(stop)),
            None => Ok(()),
        }
    }

    /// The request stop this work, or a piece it settled, observed: refuses
    /// with it even if every callback carried on as though nothing happened.
    /// Hosts running their own callbacks under a work call this after each
    /// returns, before trusting what it returned.
    pub fn check_stop(&self) -> Result<(), Error> {
        self.stopped.get().map_or(Ok(()), Err)
    }

    /// Accounts `units` of work and `bytes` of held memory, or refuses without
    /// accounting anything when either would pass a ceiling: the nested
    /// scope's first, then the request's.
    pub fn charge(&self, units: u64, bytes: ChargedBytes) -> Result<(), Error> {
        self.checkpoint()?;
        let next = self.ledger.get().plus(units, bytes);
        let refusal = match self.nested_refusal(next) {
            Some(stop) => Some(Error::NestedBudgetExceeded(stop)),
            None => self.request_refusal(next),
        };
        if let Some(refusal) = refusal {
            self.refused.set(true);
            return Err(refusal);
        }
        self.ledger.set(next);
        Ok(())
    }

    /// The request ceiling `next` would pass, named by the request budget.
    fn request_refusal(&self, next: WorkLedger) -> Option<Error> {
        let allowance = self.allowance.request;
        if allowance.admits(next) {
            return None;
        }
        Some(match allowance.work_units() {
            Some(left) if next.work_units() > left => Error::WorkCeilingReached {
                ceiling: self.budget.work_units().unwrap_or(left),
            },
            _ => Error::ByteCeilingReached {
                ceiling: self.budget.charged_bytes().map_or(0, ChargedBytes::get),
            },
        })
    }

    pub(crate) fn nested_allowance(&self) -> Option<ExecutionBudget> {
        self.allowance.nested
    }

    pub(crate) fn nested_ceilings(&self) -> Option<ExecutionBudget> {
        self.nested
    }

    pub(crate) fn lease(&self) -> &WorkerLease {
        &self.lease
    }

    /// What this work may still spend.
    pub(crate) fn remaining(&self) -> Allowance {
        self.allowance.after(self.ledger.get())
    }

    /// What children of this work are made from, shareable across threads.
    pub(crate) fn spawner(&self) -> Spawner {
        Spawner {
            budget: self.budget,
            nested: self.nested,
            cancellation: self.cancellation.clone(),
            lease: Arc::clone(&self.lease),
        }
    }

    /// Adds what settled pieces spent, after everything this work spent.
    /// They were admitted against [`remaining`](Self::remaining), so the sum
    /// stays within the budget.
    pub(crate) fn absorb(&self, spent: WorkLedger) {
        self.ledger.set(self.ledger.get().then(spent));
    }

    /// Settles one piece's answer and what it spent: a refusal it met marks
    /// this work as answering differently under a smaller allowance too, and
    /// a request stop it observed is latched here and replaces its answer.
    pub(crate) fn adopt<R, E: From<Error>>(
        &self,
        attempt: Attempt<R, E>,
    ) -> (Result<R, E>, WorkLedger) {
        if attempt.refused {
            self.refused.set(true);
        }
        let result = match attempt.stopped {
            Some(stop) => Err(E::from(self.latch(stop))),
            None => attempt.result,
        };
        (result, attempt.spent)
    }

    fn latch(&self, stop: Error) -> Error {
        let first = self.stopped.get().unwrap_or(stop);
        self.stopped.set(Some(first));
        first
    }
}

/// What a piece may spend: the request's ceilings, and the nested scope's
/// when it runs in one, each less what was settled before it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Allowance {
    pub(crate) request: ExecutionBudget,
    pub(crate) nested: Option<ExecutionBudget>,
}

impl Allowance {
    pub(crate) fn request(budget: ExecutionBudget) -> Self {
        Self {
            request: budget,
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

    /// Whether `spent` fits every ceiling.
    pub(crate) fn admits(self, spent: WorkLedger) -> bool {
        self.request.admits(spent) && self.nested.is_none_or(|nested| nested.admits(spent))
    }
}

/// One piece run under its own child work.
pub(crate) struct Attempt<R, E> {
    pub(crate) result: Result<R, E>,
    pub(crate) spent: WorkLedger,
    pub(crate) refused: bool,
    pub(crate) stopped: Option<Error>,
}

impl<R, E> Attempt<R, E> {
    /// Whether a serial run with `allowance` would have answered every charge
    /// of this attempt the same way.
    pub(crate) fn holds_under(&self, allowance: Allowance) -> bool {
        !self.refused && allowance.admits(self.spent)
    }
}

/// Makes child work on any thread: the request's budget, the nested scope's
/// ceilings, cancellation and worker lease.
#[derive(Clone, Debug)]
pub(crate) struct Spawner {
    budget: ExecutionBudget,
    nested: Option<ExecutionBudget>,
    cancellation: CancellationToken,
    lease: Arc<WorkerLease>,
}

impl Spawner {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// The same spawner, for pieces of a nested scope bounded by `ceilings`.
    pub(crate) fn within(mut self, ceilings: ExecutionBudget) -> Self {
        self.nested = Some(ceilings);
        self
    }

    /// Runs `piece` under a child of `policy` that may spend `allowance`.
    pub(crate) fn attempt<R, E>(
        &self,
        policy: ExecutionRequestPolicy,
        allowance: Allowance,
        piece: impl FnOnce(&Work) -> Result<R, E>,
    ) -> Attempt<R, E> {
        let child = self.clone().child(policy, allowance);
        let result = piece(&child);
        Attempt {
            result,
            spent: child.ledger.get(),
            refused: child.refused.get(),
            stopped: child.stopped.get(),
        }
    }

    fn child(self, policy: ExecutionRequestPolicy, allowance: Allowance) -> Work {
        Work {
            policy,
            allowance,
            budget: self.budget,
            nested: self.nested,
            cancellation: self.cancellation,
            lease: self.lease,
            ledger: Cell::new(WorkLedger::default()),
            refused: Cell::new(false),
            stopped: Cell::new(None),
        }
    }
}
