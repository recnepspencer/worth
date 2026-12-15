//! The Home is the permanent reader of durable work. Only the transient
//! execution of one turn is an obligation. A start confers no authority
//! to send, fire or renew: those checks still run at the durable cut.
use super::{Error, FrontDoorOp, Home, MAIN};
use std::sync::Arc;
use std::time::Duration;
use worth_home::{tick_of, timestamp_of, EffectDriver, WorkDue};
use worth_signal::{
    AsyncPolicy, Backoff, Batch, Command, Completion, CompletionToken, DeliveryCursor, EdgeGraph,
    NodeId, RetryLimit, RetryPolicy, Signal, Tick, TickSpan,
};
use worth_store::ReclaimLimits;
use worth_value::Timestamp;

/// How long maintenance waits after it last ran.
const MAINTENANCE: TickSpan = match TickSpan::from_secs(60) {
    Some(span) => span,
    None => TickSpan::ONE,
};
const RETRY: TickSpan = match TickSpan::from_millis(250) {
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

fn needs_backoff(error: &Error) -> bool {
    matches!(error, Error::ScheduleFailures(_) | Error::Contended { .. }) || !error.is_conflict()
}

fn report_failure(error: Error, on_error: &dyn Fn(&Error)) -> Result<(), Error> {
    if let Error::ScheduleFailures(failures) = error {
        for failure in failures {
            let event = Error::ScheduleFailures(vec![failure]);
            if event.is_fatal() {
                return Err(event);
            }
            on_error(&event);
        }
    } else if error.is_fatal() {
        return Err(error);
    } else {
        on_error(&error);
    }
    Ok(())
}

impl Lane {
    fn declare(graph: &mut EdgeGraph<Input>, at: Option<Tick>) -> Result<Self, Error> {
        let input = graph.add_input((at, 0)).map_err(signal)?;
        let policy = AsyncPolicy {
            retry: RetryPolicy {
                limit: RetryLimit::WhileDemanded,
                backoff: Backoff::Fixed(RETRY),
            },
            ..AsyncPolicy::once()
        };
        let request = graph
            .add_demanded(
                Signal::<u64, Input>::request(policy, move |r| Ok(*r.get(input)?))
                    .when(input, |v| v.0.is_some())
                    .at(input, |v| v.0.unwrap_or(Tick::ZERO)),
            )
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
    fn declare(graph: &mut EdgeGraph<Input>) -> Result<Self, Error> {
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
pub struct HomeWork<P> {
    graph: EdgeGraph<Input>,
    roots: DeliveryCursor<()>,
    pub(super) home: Home<P>,
    lanes: [(HomeTask, Lane); 3],
    lease: Deadline,
    retry: Deadline,
    refresh: bool,
}

impl<P> Home<P> {
    /// Subscribe before sampling, including on cold restart. The callback
    /// only interrupts the edge's wait and never runs durable work.
    pub fn home_work(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<HomeWork<P>, Error> {
        self.core.admit(FrontDoorOp::Schedules)?;
        let roots = self.core.rel.work_revisions();
        use std::panic::{catch_unwind, AssertUnwindSafe};
        roots
            .listen(move || drop(catch_unwind(AssertUnwindSafe(&wake))))
            .map_err(signal)?;
        HomeWork::new(self.clone(), roots)
    }
}

impl<P> HomeWork<P> {
    fn new(home: Home<P>, roots: DeliveryCursor<()>) -> Result<Self, Error> {
        let now = tick_of(home.clock()?);
        let mut graph = EdgeGraph::new();
        let at = now.after(MAINTENANCE);
        let lanes = [
            (HomeTask::Schedules, Lane::declare(&mut graph, None)?),
            (HomeTask::Effect, Lane::declare(&mut graph, None)?),
            (HomeTask::Maintenance, Lane::declare(&mut graph, at)?),
        ];
        Ok(HomeWork {
            roots,
            lease: Deadline::declare(&mut graph)?,
            retry: Deadline::declare(&mut graph)?,
            graph,
            lanes,
            home,
            refresh: true,
        })
    }
}

/// A completion ticket paired with its single-use operation.
pub type HomeTurn<'a> = (
    IssuedWork,
    Box<dyn FnOnce() -> Result<(), Error> + Send + 'a>,
);

impl<P: 'static> HomeWork<P> {
    pub fn next_wake(&self) -> Option<Tick> {
        if self.refresh {
            Some(self.graph.clock())
        } else {
            self.graph.next_wake()
        }
    }

    /// [`next_wake`](Self::next_wake) on the home clock.
    pub fn wake_deadline(&self) -> Option<Timestamp> {
        self.next_wake().map(timestamp_of)
    }

    /// How long until [`next_wake`](Self::next_wake) at `now`, in tick space
    /// so pre-epoch clocks and wakes past `Timestamp::MAX` wait accurately.
    pub fn wake_in(&self, now: Timestamp) -> Option<Duration> {
        let at = self.next_wake()?.ceiling().map_or(u64::MAX, Tick::get);
        Some(Duration::from_micros(at.saturating_sub(tick_of(now).get())))
    }

    /// A newly available effect driver adds demand even without a write.
    pub fn invalidate(&mut self) {
        self.refresh = true;
    }

    fn commit(&mut self, batch: Batch<u64, Input>) -> Result<(), Error> {
        self.graph.commit(batch).map_err(signal)
    }

    /// Bind each graph start to its operation on this Home. An adapter
    /// runs it once, inline or on a worker, and returns the ticket to complete.
    pub fn advance<'a>(
        &mut self,
        driver: Option<Arc<dyn EffectDriver + 'a>>,
        on_error: &dyn Fn(&Error),
    ) -> Result<Vec<HomeTurn<'a>>, Error> {
        let mut turns: Vec<HomeTurn<'a>> = Vec::new();
        for job in self.plan(driver.is_some(), on_error)? {
            let home = self.home.clone();
            let driver = driver.clone();
            let run = move || match job.task {
                HomeTask::Schedules => {
                    let mut failures = Vec::new();
                    let result = home.tick_schedules(worth_home::ScheduleTick {
                        branch: MAIN,
                        on_error: Some(&mut |id, error| failures.push((id, error))),
                    });
                    super::Core::schedule_result(result, failures)
                }
                HomeTask::Effect => home
                    .effects()
                    .drive_effects(driver.as_deref().ok_or(Error::LiveClosed)?, 1)
                    .map(drop),
                HomeTask::Maintenance => home
                    .storage()
                    .reclaim_within_budget(ReclaimLimits::new(64, 4 * 1024 * 1024))
                    .map(drop),
            };
            turns.push((job, Box::new(run)));
        }
        Ok(turns)
    }

    fn plan(&mut self, effects: bool, on_error: &dyn Fn(&Error)) -> Result<Vec<IssuedWork>, Error> {
        self.home.core.admit(FrontDoorOp::Schedules)?;
        let changed = self.roots.changed().map_err(signal)?;
        let mut batch = Batch::new();
        let saved = self.graph.peek(self.retry.input).map_err(signal)?;
        let retry = saved.and_then(|v| v.0);
        if let Some(at) = retry {
            if !self.retry_ready(at)? {
                return self.issue();
            }
            batch.set(self.retry.input, (None, 0));
        }
        if self.refresh || changed || retry.is_some() {
            if let Err(error) = self.sample(&mut batch, effects) {
                if error.is_fatal() {
                    return Err(error);
                }
                let settled = self.failed_plan(needs_backoff(&error));
                report_failure(error, on_error)?;
                return settled;
            }
        } else {
            batch.advance_clock(tick_of(self.home.clock()?));
        }
        self.commit(batch)?;
        self.issue()
    }

    // Pull only the retry gate. A publication during backoff must
    // neither issue stale work nor shorten the delay.
    fn retry_ready(&mut self, at: Tick) -> Result<bool, Error> {
        let mut batch = Batch::new();
        batch.advance_clock(tick_of(self.home.clock()?));
        self.commit(batch)?;
        let ready = self.graph.get(self.retry.ready);
        Ok(ready.map_err(signal)? == Some(&(Some(at), 0)))
    }

    fn failed_plan(&mut self, backoff: bool) -> Result<Vec<IssuedWork>, Error> {
        let now = tick_of(self.home.clock()?);
        let mut batch = Batch::new();
        batch.advance_clock(now);
        // Keep issued claims, discard stale inputs before any new start.
        for (task, lane) in &self.lanes {
            if *task != HomeTask::Maintenance && !lane.issued {
                batch.set(lane.input, (None, 0));
            }
        }
        batch.set(self.lease.input, (None, 0));
        let deadline = if backoff { now.after(RETRY) } else { None };
        batch.set(self.retry.input, (deadline, 0));
        self.commit(batch)?;
        let jobs = self.issue()?;
        self.refresh = deadline.is_none();
        Ok(jobs)
    }

    fn sample(&self, batch: &mut Batch<u64, Input>, enabled: bool) -> Result<(), Error> {
        let [(_, timers), (_, provider), _] = &self.lanes;
        let due: WorkDue = self
            .home
            .core
            .rel
            .work_due(MAIN, enabled && !provider.issued)?;
        let now = due.now;
        batch.advance_clock(now);
        batch.set(self.lease.input, (due.lease, 0));
        for (lane, at) in [(timers, due.schedules), (provider, due.effects)] {
            if lane.issued {
                continue;
            }
            let saved = self.graph.peek(lane.input).map_err(signal)?;
            let prior = saved.copied().unwrap_or_default();
            // Keep overdue inputs stable across unrelated publications so
            // they cannot reset an outstanding request's backoff.
            let deadline = at.map(|t| {
                if t <= now {
                    prior.0.filter(|old| *old <= now).unwrap_or(Tick::ZERO)
                } else {
                    t
                }
            });
            batch.set(lane.input, (deadline, prior.1));
        }
        Ok(())
    }

    fn issue(&mut self) -> Result<Vec<IssuedWork>, Error> {
        let settled = self.graph.settle().map_err(signal)?;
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

    /// Schedule failures and contention use the graph's fixed backoff.
    pub fn complete(
        &mut self,
        job: IssuedWork,
        result: Result<(), Error>,
        on_error: &dyn Fn(&Error),
    ) -> Result<(), Error> {
        let Err(error) = result else {
            return self.finish(job, false);
        };
        if error.is_fatal() {
            return report_failure(error, on_error);
        }
        // An observer can advance the clock. Anchor the retry first, but
        // still report the refusal if the clock or the graph fails.
        let settled = self.finish(job, needs_backoff(&error));
        report_failure(error, on_error)?;
        settled
    }

    fn finish(&mut self, job: IssuedWork, backoff: bool) -> Result<(), Error> {
        let now = tick_of(self.home.clock()?);
        let mut batch = Batch::new();
        batch.advance_clock(now);
        let (_, lane) = self
            .lanes
            .iter_mut()
            .find(|(task, _)| *task == job.task)
            .ok_or(Error::LiveClosed)?;
        let outcome = if backoff {
            Completion::Failed
        } else {
            // Advance even if the next effect has the same due instant.
            let at = now
                .after(MAINTENANCE)
                .filter(|_| job.task == HomeTask::Maintenance);
            batch.set(lane.input, (at, self.graph.commits() + 1));
            Completion::Succeeded((None, 0))
        };
        batch.complete(lane.request, job.token, outcome);
        lane.issued = false;
        self.commit(batch)?;
        self.refresh = true;
        Ok(())
    }
}
