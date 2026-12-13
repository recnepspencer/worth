//! The Home is the permanent reader of durable work. Only the transient
//! execution of one turn is an obligation. A start confers no authority
//! to send, fire or renew: those checks still run at the durable cut.
use super::{Error, FrontDoorOp, Home};
use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_relational::tick_of;
use worth_signal::{
    AsyncPolicy, Backoff, Batch, Command, Completion, CompletionToken, DeliveryCursor, Graph,
    NodeId, RetryLimit, RetryPolicy, Signal, Tick, TickSpan,
};
use worth_value::Timestamp;

const MINUTE: u64 = 60_000_000;
const RETRY: TickSpan = match TickSpan::new(250_000) {
    Some(span) => span,
    None => TickSpan::ONE,
};
type Input = (Option<Tick>, u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HomeTask {
    Schedules,
    Effect,
    Maintenance,
}

/// A linear completion ticket for the exact attempt the graph issued.
pub struct IssuedWork {
    task: HomeTask,
    token: CompletionToken,
}

impl IssuedWork {
    pub fn task(&self) -> HomeTask {
        self.task
    }
}

struct Lane {
    input: NodeId,
    request: NodeId,
    // Hold changes until the adapter returns the issued operation. In
    // particular, a reservation itself changes the durable due index.
    issued: bool,
}

fn signal(error: worth_signal::Error) -> Error {
    worth_relational::Error::Signal(error).into()
}

impl Lane {
    fn declare(graph: &mut Graph<u64, Input>, at: Option<Tick>) -> Result<Self, Error> {
        let input = graph.add_input((at, 0)).map_err(signal)?;
        let policy = AsyncPolicy {
            retry: RetryPolicy {
                limit: RetryLimit::WhileDemanded,
                backoff: Backoff::Fixed(RETRY),
            },
            ..AsyncPolicy::once()
        };
        let request = graph
            .add(
                Signal::<u64, Input>::request(policy, move |r| Ok(*r.get(input)?))
                    .when(input, |v| v.0.is_some())
                    .at(input, |v| v.0.unwrap_or(Tick::ZERO)),
            )
            .map_err(signal)?;
        graph
            .add(Signal::<u64, Input>::derive(move |r| {
                r.serving(request)?;
                Ok((None, 0))
            }))
            .map_err(signal)?;
        Ok(Self {
            input,
            request,
            issued: false,
        })
    }
}

struct Deadline {
    input: NodeId,
    ready: NodeId,
}

impl Deadline {
    fn declare(graph: &mut Graph<u64, Input>) -> Result<Self, Error> {
        let input = graph.add_input((None, 0)).map_err(signal)?;
        let ready = graph
            .add(
                Signal::<u64, Input>::derive(move |r| Ok(*r.get(input)?))
                    .when(input, |v| v.0.is_some())
                    .at(input, |v| v.0.unwrap_or(Tick::ZERO)),
            )
            .map_err(signal)?;
        Ok(Self { input, ready })
    }
}

/// One graph, one authority clock and one earliest wake for the driver.
pub struct HomeWork {
    graph: Graph<u64, Input>,
    work: Work,
    roots: DeliveryCursor<()>,
    core: std::sync::Arc<super::Core>,
    lanes: [(HomeTask, Lane); 3],
    lease: Deadline,
    retry: Deadline,
    refresh: bool,
}

impl<P> Home<P> {
    /// Subscribe before sampling, including on cold restart. The callback
    /// only interrupts the edge's wait and never runs durable work.
    pub fn home_work(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<HomeWork, Error> {
        self.core.admit(FrontDoorOp::Schedules)?;
        let roots = self.core.rel.work_revisions();
        roots
            .listen(move || {
                drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    &wake,
                )));
            })
            .map_err(signal)?;
        HomeWork::new(self.core.clone(), roots)
    }
}

impl HomeWork {
    fn new(core: std::sync::Arc<super::Core>, roots: DeliveryCursor<()>) -> Result<Self, Error> {
        let now = tick_of(core.rel.clock()?);
        let mut graph = Graph::new();
        let lanes = [
            (HomeTask::Schedules, Lane::declare(&mut graph, None)?),
            (HomeTask::Effect, Lane::declare(&mut graph, None)?),
            (
                HomeTask::Maintenance,
                Lane::declare(&mut graph, Some(Tick::new(now.get() + MINUTE)))?,
            ),
        ];
        let lease = Deadline::declare(&mut graph)?;
        let retry = Deadline::declare(&mut graph)?;
        Ok(HomeWork {
            roots,
            graph,
            lanes,
            lease,
            retry,
            core,
            refresh: true,
            work: Work::new(
                ExecutionRequestPolicy::Serial,
                ExecutionBudget::new(None, None),
                CancellationSource::new().token(),
            ),
        })
    }

    pub fn next_wake(&self) -> Option<Tick> {
        if self.refresh {
            Some(self.graph.clock())
        } else {
            self.graph.next_wake()
        }
    }

    /// A newly available effect driver adds demand even without a write.
    pub fn invalidate(&mut self) {
        self.refresh = true;
    }

    fn commit(&mut self, batch: Batch<u64, Input>) -> Result<(), Error> {
        let seq = self.graph.revision().seq().get() + 1;
        self.graph
            .commit(Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq)), batch)
            .map_err(signal)?;
        Ok(())
    }

    /// Re-read enabled indexes on publication or completion, never on an
    /// unrelated socket event. Normalize overdue facts to one stable value
    /// so an unrelated publication cannot reset a failed request's backoff.
    pub fn advance(
        &mut self,
        schedules: impl FnOnce() -> Result<Option<Tick>, Error>,
        effects: impl FnOnce() -> Result<Option<Timestamp>, Error>,
        on_error: &dyn Fn(&Error),
    ) -> Result<Vec<IssuedWork>, Error> {
        self.core.admit(FrontDoorOp::Schedules)?;
        let changed = self.roots.changed().map_err(signal)?;
        let mut batch = Batch::new();
        let retry = self
            .graph
            .peek(self.retry.input)
            .map_err(signal)?
            .and_then(|v| v.0);
        if let Some(at) = retry {
            if !self.retry_ready(at)? {
                return self.issue();
            }
            batch.set(self.retry.input, (None, 0));
        }
        if (self.refresh || changed || retry.is_some())
            && let Err(error) = self.sample(&mut batch, schedules, effects)
        {
            return self.failed_plan(error, on_error);
        }
        batch.advance_clock(tick_of(self.core.rel.clock()?));
        self.commit(batch)?;
        self.issue()
    }

    // Pull only the retry gate. A publication during backoff must
    // neither issue stale work nor shorten the delay.
    fn retry_ready(&mut self, at: Tick) -> Result<bool, Error> {
        let mut batch = Batch::new();
        batch.advance_clock(tick_of(self.core.rel.clock()?));
        self.commit(batch)?;
        let ready = self
            .graph
            .get(self.retry.ready, &self.work)
            .map_err(signal)?;
        Ok(ready == Some(&(Some(at), 0)))
    }

    fn failed_plan(
        &mut self,
        error: Error,
        on_error: &dyn Fn(&Error),
    ) -> Result<Vec<IssuedWork>, Error> {
        if error.is_fatal() {
            return Err(error);
        }
        on_error(&error);
        let now = tick_of(self.core.rel.clock()?);
        let mut batch = Batch::new();
        batch.advance_clock(now);
        // Discard the entire failed read. Existing claims still own their
        // completion slots, but no stale index may authorize a new start.
        for (task, lane) in &self.lanes {
            if *task != HomeTask::Maintenance && !lane.issued {
                batch.set(lane.input, (None, 0));
            }
        }
        batch.set(self.lease.input, (None, 0));
        let deadline = if error.is_conflict() {
            None
        } else {
            now.after(RETRY)
        };
        batch.set(self.retry.input, (deadline, 0));
        self.commit(batch)?;
        let jobs = self.issue()?;
        self.refresh = deadline.is_none();
        Ok(jobs)
    }

    fn sample(
        &self,
        batch: &mut Batch<u64, Input>,
        schedules: impl FnOnce() -> Result<Option<Tick>, Error>,
        effects: impl FnOnce() -> Result<Option<Timestamp>, Error>,
    ) -> Result<(), Error> {
        let [(_, timers), (_, provider), _] = &self.lanes;
        let schedule = (!timers.issued).then(schedules).transpose()?;
        let effect = (!provider.issued).then(effects).transpose()?;
        let (now, expiry) = self.core.rel.work_clock()?;
        let now = tick_of(now);
        batch.set(self.lease.input, (expiry.map(tick_of), 0));
        for (lane, due) in [
            (timers, schedule),
            (provider, effect.map(|v| v.map(tick_of))),
        ] {
            if let Some(at) = due {
                let prior = self
                    .graph
                    .peek(lane.input)
                    .map_err(signal)?
                    .copied()
                    .unwrap_or_default();
                let due = at.map(|t| {
                    if t <= now {
                        prior.0.filter(|old| *old <= now).unwrap_or(Tick::ZERO)
                    } else {
                        t
                    }
                });
                batch.set(lane.input, (due, prior.1));
            }
        }
        Ok(())
    }

    fn issue(&mut self) -> Result<Vec<IssuedWork>, Error> {
        let settled = self.graph.settle_eager(&self.work).map_err(signal)?;
        self.refresh = settled.changed().contains(&self.lease.ready)
            && self
                .graph
                .peek(self.lease.input)
                .map_err(signal)?
                .is_some_and(|at| at.0.is_some());
        let mut jobs = Vec::new();
        for cmd in settled.commands() {
            let Command::Start { node, token, .. } = cmd else {
                return Err(Error::LiveClosed);
            };
            let (task, lane) = self
                .lanes
                .iter_mut()
                .find(|(_, l)| l.request == *node)
                .ok_or(Error::LiveClosed)?;
            lane.issued = true;
            jobs.push(IssuedWork {
                task: *task,
                token: token.clone(),
            });
        }
        Ok(jobs)
    }

    /// A conflict retries on the next turn. Every other recoverable
    /// failure goes through the graph's fixed backoff.
    pub fn complete(
        &mut self,
        job: IssuedWork,
        result: Result<(), Error>,
        on_error: &dyn Fn(&Error),
    ) -> Result<(), Error> {
        let now = tick_of(self.core.rel.clock()?);
        let mut batch = Batch::new();
        batch.advance_clock(now);
        let (_, lane) = self
            .lanes
            .iter()
            .find(|(task, _)| *task == job.task)
            .ok_or(Error::LiveClosed)?;
        let failed = match result {
            Ok(()) => false,
            Err(error) if error.is_fatal() => return Err(error),
            Err(error) => {
                on_error(&error);
                !error.is_conflict()
            }
        };
        let outcome = if failed {
            Completion::Failed
        } else {
            // Even when the next effect has the identical due instant it
            // is a new request. Advance only after the previous attempt.
            let at = (job.task == HomeTask::Maintenance).then(|| Tick::new(now.get() + MINUTE));
            batch.set(lane.input, (at, self.graph.revision().seq().get() + 1));
            Completion::Succeeded((None, 0))
        };
        batch.complete(lane.request, job.token, outcome);
        self.commit(batch)?;
        for (task, lane) in &mut self.lanes {
            if *task == job.task {
                lane.issued = false;
            }
        }
        self.refresh = true;
        Ok(())
    }
}

/// One authorized journal head, visible branch names and their next invalidation.
// v2-guard: plain-data
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectionRevision {
    pub catalog: Vec<(String, worth_id::BranchId)>,
    pub branch: worth_id::BranchId,
    pub head: worth_id::CommitId,
    pub access: super::DisclosureFingerprint,
    pub until: Option<Timestamp>,
}

impl InspectionRevision {
    /// Journal growth alone does not invalidate an authorized snapshot.
    pub fn same_authority(&self, other: &Self) -> bool {
        self.branch == other.branch
            && self.access == other.access
            && self.until == other.until
            && self.catalog == other.catalog
    }

    /// Clock time participates in the same invalidation as journal changes.
    pub fn elapsed(&self, now: Timestamp) -> bool {
        self.until.is_some_and(|until| {
            let tick = |time: Timestamp| Tick::new(time.unix_micros().cast_unsigned() ^ (1 << 63));
            let gate = worth_signal::Temporal::AtOrAfter(tick(until));
            gate.decide(Default::default(), false, tick(now)).gate() == worth_signal::Gate::Eligible
        })
    }
}
