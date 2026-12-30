//! The Home is the permanent reader of durable work. Only the transient
//! execution of one turn is an obligation. A start confers no authority
//! to send, fire or renew: those checks still run at the durable cut.
use super::{Error, Home, MAIN};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{sync::Arc, time::Duration};
use worth_home::{tick_of, timestamp_of, EffectDriver, WorkDue, WorkLaneMask};
use worth_signal::{
    AsyncPolicy, Backoff, Batch, Command, Completion, CompletionToken, DeliveryCursor, EdgeGraph,
    NodeId, RetryLimit, RetryPolicy, Signal, SignalFamily, Tick, TickSpan,
};
use worth_value::Timestamp;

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
    more: Option<Arc<AtomicBool>>,
}
impl IssuedWork {
    pub fn task(&self) -> HomeTask {
        self.task
    }
}

struct Lane {
    input: NodeId,
    request: NodeId,
    // Hold changes until the adapter returns the issued operation.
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
    fn declare(
        graph: &mut EdgeGraph<Input>,
        at: Option<Tick>,
        retry: TickSpan,
    ) -> Result<Self, Error> {
        let input = graph.add_input((at, 0)).map_err(signal)?;
        let policy = AsyncPolicy {
            retry: RetryPolicy {
                limit: RetryLimit::WhileDemanded,
                backoff: Backoff::Fixed(retry),
            },
            ..AsyncPolicy::once()
        };
        let request = graph
            .add_demanded(
                Signal::<SignalFamily<u64, Input>>::request(policy, move |r| Ok(*r.get(input)?))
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
                Signal::<SignalFamily<u64, Input>>::derive(move |r| Ok(*r.get(input)?))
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
    roots: DeliveryCursor<WorkLaneMask>,
    pub(super) home: Home<P>,
    lanes: [(HomeTask, Lane); 3],
    lease: Deadline,
    retry: Deadline,
    refresh: bool,
    // An overdue record already counted by a bounded pass must not
    // bypass the yield on the next sample.
    continuing: bool,
}

impl<P: worth_query_decl::WorthProgram> Home<P> {
    /// Subscribe before sampling, including on cold restart. The callback
    /// only interrupts the edge's wait and never runs durable work.
    #[inline]
    pub fn home_work(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<HomeWork<P>, Error> {
        self.core.require_open()?;
        let roots = self.core.rel.work_revisions();
        use std::panic::{catch_unwind, AssertUnwindSafe};
        roots
            .listen(move || drop(catch_unwind(AssertUnwindSafe(&wake))))
            .map_err(signal)?;
        HomeWork::new(self.clone(), roots)
    }
}

impl<P: worth_query_decl::WorthProgram> HomeWork<P> {
    fn new(home: Home<P>, roots: DeliveryCursor<WorkLaneMask>) -> Result<Self, Error> {
        let now = tick_of(home.clock()?);
        let mut graph = EdgeGraph::new();
        let at = now.after(home.core.config.engine.maintenance_policy().cadence);
        let retry = home.core.config.engine.schedule_policy().retry;
        let lanes = [
            (HomeTask::Schedules, Lane::declare(&mut graph, None, retry)?),
            (HomeTask::Effect, Lane::declare(&mut graph, None, retry)?),
            (HomeTask::Maintenance, Lane::declare(&mut graph, at, retry)?),
        ];
        Ok(HomeWork {
            roots,
            lease: Deadline::declare(&mut graph)?,
            retry: Deadline::declare(&mut graph)?,
            graph,
            lanes,
            home,
            refresh: true,
            continuing: false,
        })
    }
}

/// A completion ticket paired with its single-use operation.
pub type HomeTurn<'a> = (
    IssuedWork,
    Box<dyn FnOnce() -> Result<(), Error> + Send + 'a>,
);

impl<P: worth_query_decl::WorthProgram> HomeWork<P> {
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

    /// How long until [`next_wake`](Self::next_wake) at `now` in tick space.
    pub fn wake_in(&self, now: Timestamp) -> Option<Duration> {
        let at = self.next_wake()?.ceiling().map_or(u64::MAX, Tick::get);
        Some(Duration::from_micros(at.saturating_sub(tick_of(now).get())))
    }

    pub fn invalidate(&mut self) {
        self.refresh = true;
    }

    fn commit(&mut self, batch: Batch<u64, Input>) -> Result<(), Error> {
        self.graph.commit(batch).map_err(signal)
    }

    /// Bind each graph start to its operation on this Home.
    pub fn advance<'a>(
        &mut self,
        driver: Option<Arc<dyn EffectDriver + 'a>>,
        on_error: &dyn Fn(&Error),
    ) -> Result<Vec<HomeTurn<'a>>, Error> {
        let mut turns: Vec<HomeTurn<'a>> = Vec::new();
        for job in self.plan(driver.is_some(), on_error)? {
            let (home, driver) = (self.home.clone(), driver.clone());
            let more = job.more.clone();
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
                HomeTask::Maintenance => {
                    let pending = home.storage().maintain()?;
                    if let Some(more) = more {
                        more.store(pending, Ordering::Release);
                    }
                    Ok(())
                }
            };
            turns.push((job, Box::new(run)));
        }
        Ok(turns)
    }

    fn plan(&mut self, effects: bool, on_error: &dyn Fn(&Error)) -> Result<Vec<IssuedWork>, Error> {
        self.home.core.require_open()?;
        let changed = WorkLaneMask::take(&self.roots)?.intersects(WorkLaneMask::HOME_WORK);
        let mut batch = Batch::new();
        let retry = self.peek(self.retry.input)?.0;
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

    // Pull only the retry gate so backoff is not shortened.
    fn retry_ready(&mut self, at: Tick) -> Result<bool, Error> {
        let mut batch = Batch::new();
        batch.advance_clock(tick_of(self.home.clock()?));
        self.commit(batch)?;
        Ok(self.graph.get(self.retry.ready).map_err(signal)? == Some(&(Some(at), 0)))
    }
    fn failed_plan(&mut self, backoff: bool) -> Result<Vec<IssuedWork>, Error> {
        let now = tick_of(self.home.clock()?);
        let mut batch = Batch::new();
        batch.advance_clock(now);
        for (task, lane) in &self.lanes {
            if *task != HomeTask::Maintenance && !lane.issued {
                batch.set(lane.input, (None, 0));
            }
        }
        batch.set(self.lease.input, (None, 0));
        let deadline = backoff
            .then(|| now.after(self.home.core.config.engine.schedule_policy().retry))
            .flatten();
        batch.set(self.retry.input, (deadline, 0));
        self.commit(batch)?;
        let jobs = self.issue()?;
        self.refresh = deadline.is_none();
        Ok(jobs)
    }

    fn peek(&self, node: NodeId) -> Result<Input, Error> {
        Ok(self
            .graph
            .peek(node)
            .map_err(signal)?
            .copied()
            .unwrap_or_default())
    }

    fn sample(&self, batch: &mut Batch<u64, Input>, enabled: bool) -> Result<(), Error> {
        let [(_, timers), (_, provider), (_, maint)] = &self.lanes;
        let due: WorkDue = self
            .home
            .core
            .rel
            .work_due(MAIN, enabled && !provider.issued)?;
        let now = due.now;
        batch.advance_clock(now);
        batch.set(self.lease.input, (due.lease, 0));
        let exp = (!maint.issued)
            .then(|| self.home.core.rel.next_record_expiry())
            .transpose()?
            .flatten()
            .map(tick_of);
        for (lane, at) in [(timers, due.schedules), (provider, due.effects)] {
            if !lane.issued {
                let prior = self.peek(lane.input)?;
                batch.set(lane.input, (at.map(|t| overdue(t, now, prior.0)), prior.1));
            }
        }
        if let Some(t) = exp.filter(|t| !self.continuing || *t > now) {
            let prior = self.peek(maint.input)?;
            if prior.0.is_none_or(|old| t < old) {
                batch.set(maint.input, (Some(overdue(t, now, prior.0)), prior.1));
            }
        }
        Ok(())
    }

    fn issue(&mut self) -> Result<Vec<IssuedWork>, Error> {
        let settled = self.graph.settle().map_err(signal)?;
        self.refresh = settled.changed().contains(&self.lease.ready)
            && self.peek(self.lease.input)?.0.is_some();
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
                more: (*task == HomeTask::Maintenance).then(Arc::default),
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
        let settled = self.finish(job, needs_backoff(&error));
        report_failure(error, on_error)?;
        settled
    }

    fn finish(&mut self, job: IssuedWork, backoff: bool) -> Result<(), Error> {
        let now = tick_of(self.home.clock()?);
        let next_maint = if !backoff && job.task == HomeTask::Maintenance {
            let policy = self.home.core.config.engine.maintenance_policy();
            self.continuing = job.more.is_some_and(|more| more.load(Ordering::Acquire));
            let delay = if self.continuing {
                policy.continuation.min(policy.cadence)
            } else {
                policy.cadence
            };
            let base = now.after(delay);
            match self.home.core.rel.next_record_expiry()?.map(tick_of) {
                Some(t) if t <= now && self.continuing => base,
                Some(t) if t <= now => Some(now),
                Some(t) => Some(base.map_or(t, |b| b.min(t))),
                None => base,
            }
        } else {
            None
        };
        let commits = self.graph.commits() + 1;
        let mut batch = Batch::new();
        batch.advance_clock(now);
        let (_, lane) = self
            .lanes
            .iter_mut()
            .find(|(t, _)| *t == job.task)
            .ok_or(Error::LiveClosed)?;
        let outcome = if backoff {
            Completion::Failed
        } else {
            batch.set(lane.input, (next_maint, commits));
            Completion::Succeeded((None, 0))
        };
        batch.complete(lane.request, job.token, outcome);
        lane.issued = false;
        self.commit(batch)?;
        self.refresh = true;
        Ok(())
    }
}
fn overdue(t: Tick, now: Tick, prior: Option<Tick>) -> Tick {
    if t <= now {
        prior.filter(|old| *old <= now).unwrap_or(Tick::ZERO)
    } else {
        t
    }
}
