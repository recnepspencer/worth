//! The Home is the permanent reader of durable work. Only the transient
//! execution of one turn is an obligation. A start confers no authority
//! to send, fire or renew: those checks still run at the durable cut.

mod turn;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_home::{tick_of, timestamp_of, EffectDriver, ScheduleTick, WorkDue, WorkLaneMask};
use worth_query_decl::WorthProgram;
use worth_query_host::{Error, Home, MAIN};
use worth_query_runtime::{
    error_from_inner, error_inner, error_into_inner, run_schedules, schedule_result, Core,
    ErrorInner, RuntimeHome, ScheduleRegistry,
};
use worth_signal::{
    AsyncPolicy, Backoff, Batch, Command, Completion, CompletionToken, DeliveryCursor, EdgeGraph,
    NodeId, RetryLimit, RetryPolicy, Signal, SignalFamily, Tick, TickSpan,
};
use worth_value::Timestamp;

use crate::ops_home::{maintain_core, OpsHome};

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
    issued: bool,
}

fn signal(error: worth_signal::Error) -> Error {
    worth_relational::Error::Signal(error).into()
}

fn needs_backoff(error: &Error) -> bool {
    matches!(
        error_inner(error),
        ErrorInner::ScheduleFailures(_) | ErrorInner::Contended { .. }
    ) || !error.is_conflict()
}

fn report_failure(error: Error, on_error: &dyn Fn(&Error)) -> Result<(), Error> {
    if matches!(error_inner(&error), ErrorInner::ScheduleFailures(_)) {
        if let ErrorInner::ScheduleFailures(failures) = error_into_inner(error) {
            for failure in failures {
                let event = error_from_inner(ErrorInner::ScheduleFailures(vec![failure]));
                if event.is_fatal() {
                    return Err(event);
                }
                on_error(&event);
            }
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
pub struct HomeWork<P: worth_query_decl::lowering::ProgramScope> {
    graph: EdgeGraph<Input>,
    roots: DeliveryCursor<WorkLaneMask>,
    pub(crate) home: Home<P>,
    lanes: [(HomeTask, Lane); 3],
    lease: Deadline,
    retry: Deadline,
    refresh: bool,
    continuing: bool,
}

impl<P: WorthProgram> OpsHome<'_, P> {
    /// Subscribe before sampling, including on cold restart. The callback
    /// only interrupts the edge's wait and never runs durable work.
    #[inline]
    pub fn home_work(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<HomeWork<P>, Error> {
        self.core().require_open()?;
        let roots = self.core().rel.work_revisions();
        use std::panic::{catch_unwind, AssertUnwindSafe};
        roots
            .listen(move || drop(catch_unwind(AssertUnwindSafe(&wake))))
            .map_err(signal)?;
        HomeWork::new(self.home.clone(), roots)
    }
}

impl<P: WorthProgram> HomeWork<P> {
    pub(crate) fn core(&self) -> &Arc<Core> {
        <Home<P> as RuntimeHome<P>>::runtime_core(&self.home)
    }

    pub(crate) fn schedules(&self) -> &Arc<ScheduleRegistry> {
        <Home<P> as RuntimeHome<P>>::runtime_schedules(&self.home)
    }

    pub(crate) fn new(home: Home<P>, roots: DeliveryCursor<WorkLaneMask>) -> Result<Self, Error> {
        let core = <Home<P> as RuntimeHome<P>>::runtime_core(&home);
        let now = tick_of(core.now()?);
        let mut graph = EdgeGraph::new();
        let at = now.after(core.engine_config().maintenance_policy().cadence);
        let retry = core.engine_config().schedule_policy().retry;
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

impl<P: WorthProgram> HomeWork<P> {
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
            let core = self.core().clone();
            let schedules = self.schedules().clone();
            let driver = driver.clone();
            let more = job.more.clone();
            let run = move || match job.task {
                HomeTask::Schedules => {
                    let mut failures = Vec::new();
                    let result = run_schedules(
                        &core,
                        &schedules,
                        ScheduleTick {
                            branch: MAIN,
                            on_error: Some(&mut |id, error| failures.push((id, error))),
                        },
                    );
                    schedule_result(result, failures)
                }
                HomeTask::Effect => {
                    core.require_open()?;
                    let driver = driver.as_deref().ok_or_else(Error::live_closed)?;
                    core.rel.drive_effects(driver, 1).map(drop)?;
                    Ok(())
                }
                HomeTask::Maintenance => {
                    let pending = maintain_core(&core)?;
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
        self.core().require_open()?;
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
            batch.advance_clock(tick_of(self.core().now()?));
        }
        self.commit(batch)?;
        self.issue()
    }

    fn retry_ready(&mut self, at: Tick) -> Result<bool, Error> {
        let mut batch = Batch::new();
        batch.advance_clock(tick_of(self.core().now()?));
        self.commit(batch)?;
        Ok(self.graph.get(self.retry.ready).map_err(signal)? == Some(&(Some(at), 0)))
    }

    fn failed_plan(&mut self, backoff: bool) -> Result<Vec<IssuedWork>, Error> {
        let now = tick_of(self.core().now()?);
        let mut batch = Batch::new();
        batch.advance_clock(now);
        for (task, lane) in &self.lanes {
            if *task != HomeTask::Maintenance && !lane.issued {
                batch.set(lane.input, (None, 0));
            }
        }
        batch.set(self.lease.input, (None, 0));
        let deadline = backoff
            .then(|| now.after(self.core().engine_config().schedule_policy().retry))
            .flatten();
        batch.set(self.retry.input, (deadline, 0));
        self.commit(batch)?;
        let jobs = self.issue()?;
        self.refresh = deadline.is_none();
        Ok(jobs)
    }
}

fn overdue(t: Tick, now: Tick, prior: Option<Tick>) -> Tick {
    if t <= now {
        prior.filter(|old| *old <= now).unwrap_or(Tick::ZERO)
    } else {
        t
    }
}
