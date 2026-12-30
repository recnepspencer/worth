//! A budgeted, cancellable unit of work and the operations that run under it.

use std::cell::Cell;

mod replay;
pub use replay::CostRecord;
pub(crate) use replay::{Event, Recorder};

use crate::allowance::{Allowance, RemainingBalance, StaticCeiling};
use crate::budget::{ExecutionBudget, ExecutionRequestPolicy, Passed};
use crate::cancellation::CancellationToken;
use crate::helping::HelperThreads;
use crate::kernel;
use crate::lease::{SharedWorkers, WorkerLease};
use crate::ledger::{ChargedBytes, WorkLedger};
use crate::refusals::Refusals;
use crate::Error;

/// Work a request runs: its thread policy, what it may still spend, what it
/// spent, and whether its requester stopped it.
///
/// [`map_ordered`](Self::map_ordered), [`speculate_ordered_waves`](Self::speculate_ordered_waves),
/// [`reduce`](Self::reduce) answer exactly what a serial run answers,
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
///
/// Only a platform owner issues a request's root work, through
/// [`issue_root_work`]; a caller receives a borrowed `&Work` from the owner
/// and spends under the budget and token the owner bound to it.
#[derive(Debug)]
pub struct Work {
    policy: ExecutionRequestPolicy,
    /// What this piece may spend: the request's ceilings, and those of the
    /// nested scope it runs in, less what was settled before it.
    allowance: Allowance,
    /// The request's budget, whose ceilings refusals name.
    budget: ExecutionBudget,
    /// The ceilings of the nested scope this piece runs in, if any.
    nested: Option<StaticCeiling>,
    cancellation: CancellationToken,
    lease: WorkerLease,
    /// Shared by every piece of the request.
    refusals: Refusals,
    pub(crate) in_ordered_batch: bool,
    pub(crate) events: Recorder,
    ledger: Cell<WorkLedger>,
    demand: Cell<WorkLedger>,
    refused: Cell<bool>,
    /// The first request ceiling this work, or a piece it settled, refused.
    exceeded: Cell<Option<Error>>,
    stopped: Cell<Option<Error>>,
}

/// The root work of one request, run under `policy`, spending at most
/// `budget` and stopped by whoever owns `cancellation`. Only platform owners
/// issue root work: the managed compute job, live reads, commit settlement
/// and the engine's own law checks. No facade re-exports this, and
/// `tools/choke_audit` confines its callers.
pub fn issue_root_work(
    policy: ExecutionRequestPolicy,
    budget: ExecutionBudget,
    cancellation: CancellationToken,
) -> Work {
    let lease = WorkerLease::new(policy.max_workers().get());
    root(policy, lease, budget, cancellation)
}

impl SharedWorkers {
    /// A fresh ledger and cancellation token on this shared team.
    pub fn issue_root_work(
        &self,
        budget: ExecutionBudget,
        cancellation: CancellationToken,
    ) -> Work {
        root(self.policy(), self.lease(), budget, cancellation)
    }
}

fn root(
    policy: ExecutionRequestPolicy,
    lease: WorkerLease,
    budget: ExecutionBudget,
    cancellation: CancellationToken,
) -> Work {
    let spawner = Spawner {
        budget,
        nested: None,
        cancellation,
        lease,
        refusals: Refusals::default(),
        recording: false,
        in_ordered_batch: false,
    };
    spawner.child(policy, Allowance::request(budget))
}

impl Work {
    /// This work, every helper it and its pieces run on reported to
    /// `threads` while it runs a piece.
    #[must_use]
    pub fn reporting(mut self, threads: &HelperThreads) -> Self {
        self.lease.report_to(threads);
        self
    }

    /// A later stage may tighten the request. Earlier spending and peak
    /// demand still count even if the new limit is below either of them.
    pub fn narrow(
        &mut self,
        budget: ExecutionBudget,
        stop: CancellationToken,
    ) -> Result<(), Error> {
        self.budget = self.budget.narrow(budget);
        self.allowance = Allowance::request(self.budget);
        self.cancellation = self.cancellation.or(stop);
        self.checkpoint()?;
        let peak = self.peak_demand();
        self.admit(
            WorkLedger::default(),
            peak.work_units(),
            peak.charged_bytes(),
        )
    }

    pub fn policy(&self) -> ExecutionRequestPolicy {
        self.policy
    }

    /// The most work units this work may spend: the request's ceiling,
    /// narrowed by the nested scope it runs in. Every piece of a scope reads
    /// the same one, whatever earlier pieces spent, so a piece answers alike
    /// under every policy. `None` only on platform-owned work.
    pub fn work_unit_ceiling(&self) -> Option<u64> {
        self.ceilings().work_units()
    }

    /// The most bytes this work may charge, read like
    /// [`work_unit_ceiling`](Self::work_unit_ceiling).
    pub fn byte_ceiling(&self) -> Option<ChargedBytes> {
        self.ceilings().charged_bytes()
    }

    // Never handed out as a budget: platform-owned work is unbounded, and a
    // caller holding its ceilings could open a request without any.
    fn ceilings(&self) -> ExecutionBudget {
        self.nested
            .map_or(self.budget, |nested| self.budget.narrow(nested.get()))
    }

    /// What this work has spent, including every operation it settled.
    pub fn ledger(&self) -> WorkLedger {
        self.ledger.get()
    }

    /// Includes both accepted charges and requests a loan declined locally.
    pub(crate) fn peak_demand(&self) -> WorkLedger {
        self.demand.get().peak(self.ledger())
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// Refuses once the requester has stopped the request, latching the
    /// stop so the work answers it from then on.
    pub fn checkpoint(&self) -> Result<(), Error> {
        self.events.push(Event::Checkpoint);
        self.observe_stop()
    }

    fn observe_stop(&self) -> Result<(), Error> {
        let stop = match self.stopped.get() {
            Some(stop) => stop,
            None => match self.cancellation.stopped() {
                Some(stop) => self.latch(stop),
                None => return Ok(()),
            },
        };
        self.refusals.record(Some(stop));
        Err(stop)
    }

    /// The request stop this work, or a piece it settled, observed: refuses
    /// with it even if every callback carried on as though nothing happened.
    /// Hosts running their own callbacks under a work call this after each
    /// returns, before trusting what it returned.
    pub fn check_stop(&self) -> Result<(), Error> {
        self.stopped.get().map_or(Ok(()), Err)
    }

    /// The first request ceiling this work, or a piece it settled, refused a
    /// charge at, even if every callback carried on past the refusal. A
    /// nested scope's refusal is local and never counts. An owner for whom
    /// passing the request budget ends the request refuses with this after
    /// its callback returns, whatever the callback returned.
    pub fn exceeded(&self) -> Option<Error> {
        self.exceeded.get()
    }

    /// The first stop that ends the request: a ceiling it reached or a stop
    /// it observed, even if every callback carried on. It asks nothing new
    /// of the token, so it costs and records nothing.
    pub fn first_stop(&self) -> Option<Error> {
        kernel::first_stop(self.exceeded.get(), self.stopped.get())
    }

    /// Refuses with [`first_stop`](Self::first_stop), or with a cancellation
    /// that arrived since. An owner calls this around a callback it lends
    /// this work to, before trusting what the callback returned.
    pub fn require_running(&self) -> Result<(), Error> {
        self.first_stop().map_or_else(|| self.checkpoint(), Err)
    }

    /// Whether this work, a piece it settled or a scope nested in it refused
    /// a charge, handled or not. What such a piece answers may differ under
    /// another budget, so an owner must not keep it for other requests.
    pub fn refused(&self) -> bool {
        self.refused.get()
    }

    /// Observe the executing piece through a shared request snapshot.
    pub fn refusals(&self) -> Refusals {
        self.refusals.observe()
    }

    /// Accounts `units` of work and `bytes` of held memory, or refuses without
    /// accounting anything when either would pass a ceiling: the nested
    /// scope's first, then the request's. A ceiling is passed exactly when
    /// the exact sum of what is held and the charge is above it, however
    /// close to `u64::MAX` either is.
    pub fn charge(&self, units: u64, bytes: ChargedBytes) -> Result<(), Error> {
        self.checkpoint()?;
        let held = self.ledger.get();
        self.admit(held, units, bytes)?;
        self.events.push(Event::Debit(units, bytes));
        self.ledger.set(held.plus(units, bytes));
        Ok(())
    }

    /// Measure a closed computation on this request's remaining balance.
    /// Its own ledger starts at zero, even if the parent has saturated.
    /// A handled refusal makes the measurement ineligible for sharing.
    pub fn measure<R, E: From<Error>>(
        &self,
        run: impl FnOnce(&Work) -> Result<R, E>,
    ) -> Result<(R, Option<WorkLedger>), E> {
        self.nested(crate::unbounded_budget(), |piece| {
            let value = run(piece)?;
            Ok((value, (!piece.refused()).then(|| piece.ledger())))
        })
    }

    /// Debit an already measured calculation, preserving its parallel span.
    /// The ordinary loan event also carries the debit into enclosing recordings.
    pub fn charge_recorded(&self, units: u64, span: u64, bytes: ChargedBytes) -> Result<(), Error> {
        let spent = WorkLedger::recorded(units, span, bytes)?;
        self.lend(|_| {
            (
                Reading {
                    spent,
                    asked: spent,
                },
                (),
            )
        })
    }

    fn record_demand(&self, held: WorkLedger, asked: WorkLedger) {
        self.demand.set(self.demand.get().peak(held.then(asked)));
    }

    /// Lend the current balance to a foreign meter. Its domain result travels
    /// inside R. Settlement charges the granted prefix even on a stop and
    /// checks denied demand against the balance before that debit.
    pub fn lend<R>(&self, piece: impl FnOnce(&Loan<'_>) -> (Reading, R)) -> Result<R, Error> {
        self.checkpoint()?;
        let (Reading { spent, asked }, answer) = piece(&Loan {
            work: self,
            balance: self.remaining().balance(),
        });
        // A callback can also charge its parent directly. Never overdraw it.
        let held = self.ledger();
        self.events.push(Event::Loan(spent, asked));
        self.record_demand(held, asked);
        if self.allowance.admits_more(held, spent) {
            self.ledger.set(held.then(spent));
        }
        let admitted = self.admit(held, asked.work_units(), asked.charged_bytes());
        self.checkpoint()?;
        admitted.map(|()| answer)
    }

    fn admit(&self, held: WorkLedger, units: u64, bytes: ChargedBytes) -> Result<(), Error> {
        let refusal = match self.nested_refusal(held, units, bytes) {
            Some(stop) => Error::NestedBudgetExceeded(stop),
            None => match self.request_refusal(held, units, bytes) {
                Some(refusal) => {
                    self.exceed(Some(refusal));
                    refusal
                }
                None => return Ok(()),
            },
        };
        self.refused.set(true);
        self.refusals
            .record((!matches!(refusal, Error::NestedBudgetExceeded(_))).then_some(refusal));
        Err(refusal)
    }

    /// The request ceiling the charge would pass, named by the request budget.
    fn request_refusal(&self, held: WorkLedger, units: u64, bytes: ChargedBytes) -> Option<Error> {
        Some(match self.allowance.request.passed(held, units, bytes)? {
            Passed::Work => Error::WorkCeilingReached {
                ceiling: self.budget.work_units().unwrap_or(0),
            },
            Passed::Bytes => Error::ByteCeilingReached {
                ceiling: self.budget.charged_bytes().map_or(0, ChargedBytes::get),
            },
        })
    }

    pub(crate) fn nested_allowance(&self) -> Option<RemainingBalance> {
        self.allowance.nested
    }

    pub(crate) fn nested_ceilings(&self) -> Option<StaticCeiling> {
        self.nested
    }

    /// Account for the calling thread across a whole compute callback,
    /// including work outside ordered batches. Nested calls reuse its slot.
    pub fn run_admitted<R, E: From<Error>>(
        &self,
        run: impl FnOnce() -> Result<R, E>,
    ) -> Result<R, E> {
        let _caller = self.enter_batch();
        self.checkpoint()?;
        run()
    }

    pub(crate) fn enter_batch(&self) -> Option<crate::lease::Caller<'_>> {
        self.lease.enter(&self.cancellation)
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
            lease: self.lease.clone(),
            refusals: self.refusals.clone(),
            recording: self.events.active(),
            in_ordered_batch: self.in_ordered_batch,
        }
    }

    /// A synchronous scope always settles here. Share the current observation
    /// so the callback can charge either work without losing a refusal.
    pub(crate) fn nested_child(&self, ceilings: StaticCeiling, allowance: Allowance) -> Work {
        let mut child = self.spawner().child(self.policy(), allowance);
        child.nested = Some(ceilings);
        child.refusals = self.refusals();
        child
    }

    pub(crate) fn run_piece<R, E>(
        self,
        piece: impl FnOnce(&Work) -> Result<R, E>,
    ) -> Attempt<R, E> {
        // Capture inside the child lifetime. An unwound speculative piece
        // cannot be reused, and a reached one still has a ledger to settle.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| piece(&self)));
        Attempt {
            cost: self
                .events
                .finish()
                .filter(|_| result.is_ok() && !self.refused() && self.check_stop().is_ok()),
            result,
            prefix: replay::Prefix {
                spent: self.ledger.get(),
                peak: self.peak_demand(),
            },
            refused: self.refused.get(),
            exceeded: self.exceeded.get(),
            stopped: self.stopped.get(),
        }
    }

    /// Commit the serial piece before exposing its result to any caller.
    /// A reached unwind carries its charges through ordered pieces and nested scopes
    /// until the enclosing ordered operation can name its input index.
    pub(crate) fn adopt<R, E: From<Error>>(
        &self,
        attempt: Attempt<R, E>,
        longest: &mut u64,
        index: Option<usize>,
    ) -> Result<R, E> {
        // A nested callback may have spent directly on this work since the
        // child opened. Admit its entire debit against the current balance.
        let held = self.ledger.get();
        let spent = attempt.prefix.spent;
        // Only ordered pieces had a separate observation to report.
        if index.is_some() && (attempt.refused || attempt.stopped.is_some()) {
            self.refusals.record(attempt.exceeded.or(attempt.stopped));
        }
        self.record_demand(held, attempt.prefix.peak);
        self.exceed(attempt.exceeded);
        let admission = self.admit(held, spent.work_units(), spent.charged_bytes());
        if admission.is_ok() {
            self.ledger.set(held.add_piece(spent, longest));
        }
        if attempt.refused {
            self.refused.set(true);
        }
        let (latched, answered) = kernel::settle_stop(self.stopped.get(), attempt.stopped);
        self.stopped.set(latched);
        if let Some(stop) = answered {
            return Err(E::from(stop));
        }
        match attempt.result {
            Ok(result) => admission.map_err(E::from).and(result),
            Err(payload) => match index {
                Some(index) => Err(Error::WorkerPanicked { index }.into()),
                None => std::panic::resume_unwind(payload),
            },
        }
    }

    /// Records `refusal` unless an earlier request ceiling refusal is.
    fn exceed(&self, refusal: Option<Error>) {
        if self.exceeded.get().is_none() {
            self.exceeded.set(refusal);
        }
    }

    /// Latches `stop` unless an earlier stop is latched, and answers the
    /// first.
    fn latch(&self, stop: Error) -> Error {
        let (latched, first) = kernel::latch(self.stopped.get(), stop);
        self.stopped.set(latched);
        first
    }
}

/// One piece run under its own child work.
pub(crate) struct Attempt<R, E> {
    pub(crate) cost: Option<CostRecord>,
    pub(crate) result: std::thread::Result<Result<R, E>>,
    prefix: replay::Prefix,
    pub(crate) refused: bool,
    pub(crate) exceeded: Option<Error>,
    pub(crate) stopped: Option<Error>,
}

impl<R, E> Attempt<R, E> {
    pub(crate) fn spent(&self) -> WorkLedger {
        self.prefix.spent
    }

    /// Whether a serial run with `allowance` would have answered every charge
    /// of this attempt the same way.
    pub(crate) fn holds_under(&self, allowance: Allowance) -> bool {
        self.result.is_ok() && !self.refused && self.prefix.holds_under(allowance)
    }
}

/// Makes child work on any thread: the request's budget, the nested scope's
/// ceilings, cancellation and worker lease.
#[derive(Clone, Debug)]
pub(crate) struct Spawner {
    recording: bool,
    budget: ExecutionBudget,
    nested: Option<StaticCeiling>,
    cancellation: CancellationToken,
    lease: WorkerLease,
    /// Shared by every piece of the request.
    refusals: Refusals,
    pub(crate) in_ordered_batch: bool,
}

impl Spawner {
    /// Ordered callbacks already run on a request worker. Further maps
    /// stay there even if the outer batch left spare helpers.
    pub(crate) fn ordered_child(mut self) -> Self {
        self.in_ordered_batch = true;
        self
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// Runs `piece` under a child of `policy` that may spend `allowance`.
    pub(crate) fn attempt<R, E>(
        &self,
        policy: ExecutionRequestPolicy,
        allowance: Allowance,
        piece: impl FnOnce(&Work) -> Result<R, E>,
    ) -> Attempt<R, E> {
        let child = self.clone().child(policy, allowance);
        self.refusals.attempt(|| child.run_piece(piece))
    }

    fn child(self, policy: ExecutionRequestPolicy, allowance: Allowance) -> Work {
        Work {
            policy,
            allowance,
            budget: self.budget,
            nested: self.nested,
            cancellation: self.cancellation,
            lease: self.lease,
            refusals: self.refusals,
            in_ordered_batch: self.in_ordered_batch,
            events: Recorder::new(self.recording),
            ledger: Cell::new(WorkLedger::default()),
            demand: Cell::default(),
            refused: Cell::new(false),
            exceeded: Cell::new(None),
            stopped: Cell::new(None),
        }
    }
}

/// A balance borrowed for one invocation of a foreign meter.
pub struct Loan<'w> {
    work: &'w Work,
    balance: ExecutionBudget,
}

impl Loan<'_> {
    /// For the meter adapter only. Pieces observe reservation answers.
    pub fn unit_ceiling(&self) -> Option<u64> {
        self.balance.work_units()
    }
    /// For the meter adapter only.
    pub fn byte_ceiling(&self) -> Option<ChargedBytes> {
        self.balance.charged_bytes()
    }
    pub fn is_stopped(&self) -> bool {
        self.work.checkpoint().is_err()
    }
}

/// Cumulative work and memory reported by a meter.
#[derive(Clone, Copy, Debug, Default)]
// v2-guard: plain-data
pub struct Usage {
    pub units: u64,
    pub bytes: ChargedBytes,
}

/// The granted prefix and peak cumulative demand, including denied requests.
pub struct Reading {
    spent: WorkLedger,
    asked: WorkLedger,
}

impl Reading {
    /// Only the trusted meter adapter can attest to the actual reservations.
    pub fn of_meter(spent: Usage, asked: Usage) -> Result<Self, Error> {
        if spent.units > asked.units || spent.bytes > asked.bytes {
            return Err(Error::InvalidReading);
        }
        let ledger = |u: Usage| WorkLedger::default().plus(u.units, u.bytes);
        Ok(Self {
            spent: ledger(spent),
            asked: ledger(asked),
        })
    }
}
