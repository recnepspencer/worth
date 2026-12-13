//! A disclosed change and an authority change are separate inputs to one
//! request. Only the former is paced. A newer authority observation always
//! wins, including while an earlier change is waiting or being retried.

use std::sync::{Arc, Mutex};
use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_signal::{
    AsyncPolicy, Backoff, Batch, Command, Completion, Graph, NodeId, RetryLimit, RetryPolicy,
    Serving, Signal, Tick, TickSpan,
};

use super::{Frame, Pace};
use crate::{home::Core, kernel::PollPlan, Error};

pub(super) struct Demand {
    pace: Pace,
    active: Mutex<Option<Box<Refresh>>>,
}

struct Refresh {
    core: Arc<Core>,
    graph: Graph<u64, (u64, u64)>,
    authority: NodeId,
    changes: NodeId,
}

impl Demand {
    pub(super) fn new(pace: Pace) -> Self {
        Self {
            pace,
            active: Mutex::default(),
        }
    }

    pub(super) fn clear(&self) {
        if let Ok(mut active) = self.active.lock() {
            *active = None;
        }
    }

    pub(super) fn next_wake(&self) -> Option<Tick> {
        self.active.lock().ok()?.as_ref()?.graph.next_wake()
    }

    pub(super) fn deadline(&self) -> Option<i64> {
        let (wake, core) = {
            let active = self.active.lock().ok()?;
            let refresh = active.as_ref()?;
            (refresh.graph.next_wake()?, refresh.core.clone())
        };
        // The reactor takes wall instants. Translate the remaining duration
        // afresh even if wall time jumped while the socket was parked.
        let now = core.config.clock.monotonic().nanos() / 1000;
        if now >= wake.get() {
            return Some(i64::MIN);
        }
        let Ok(wall) = core.now() else {
            return Some(i64::MIN);
        };
        let delay = i64::try_from(wake.get().saturating_sub(now)).unwrap_or(i64::MAX);
        Some(wall.unix_micros().saturating_add(delay))
    }

    pub(super) fn poll<R, D>(
        &self,
        core: &Arc<Core>,
        plan: PollPlan,
        mut evaluate: impl FnMut() -> Result<Option<Frame<R, D>>, Error>,
    ) -> Result<Frame<R, D>, Error> {
        // Only the mutable page polls. No lock spans a query or its callbacks.
        let active = self.active.lock()?.take();
        let mut refresh = match active {
            Some(refresh) => refresh,
            None if matches!(plan, PollPlan::Paced { changed: false }) => return Ok(Frame::Quiet),
            None => Box::new(Refresh::new(core, self.pace).map_err(signal)?),
        };
        // A discarded disclosure is itself an authority edge. Admit it
        // once now. Further races and failed reads wait on the graph.
        let result = match refresh.settle(plan, &mut evaluate) {
            Ok(None) => refresh.settle(PollPlan::Now, evaluate),
            result => result,
        };
        let wake = refresh.graph.next_wake();
        // Immediate pages have no temporal history. Retain their graph only
        // during backoff, never per idle socket.
        if self.pace.0.is_some() || wake.is_some() {
            *self.active.lock()? = Some(refresh);
        }
        match (result, wake) {
            (Ok(None | Some(Frame::Quiet)), Some(until)) => Ok(Frame::Pending { until }),
            (Err(error), Some(until)) if error.spec().retryable => Ok(Frame::Pending { until }),
            (result, _) => Ok(result?.unwrap_or(Frame::Quiet)),
        }
    }
}

impl Refresh {
    fn new(core: &Arc<Core>, pace: Pace) -> Result<Self, worth_signal::Error> {
        let mut graph = Graph::new();
        let authority = graph.add_input((0, 0))?;
        let changes = graph.add_input((0, 0))?;
        let changed = Signal::<u64, (u64, u64)>::derive(move |r| r.get(changes).copied())
            .when(changes, |n| n.1 != 0);
        let eligible = graph.add(match pace.0 {
            Some(time) => changed.pace(time),
            None => changed,
        })?;
        let policy = AsyncPolicy {
            retry: RetryPolicy {
                limit: RetryLimit::WhileDemanded,
                backoff: Backoff::Exponential {
                    initial: TickSpan::new(1_000).ok_or(worth_signal::Error::TimeOverflow)?,
                    cap: TickSpan::new(1_000_000).ok_or(worth_signal::Error::TimeOverflow)?,
                },
            },
            ..AsyncPolicy::once()
        };
        // Keep the two generations distinct. An authority move refreshes
        // immediately without consuming an outstanding trailing edge. A
        // newer paced input withdraws any retry of the previous generation.
        let request = graph.add(Signal::request(policy, move |r| {
            let &(force, _) = r.get(authority)?;
            let &(_, current) = r.get(changes)?;
            if force >= current && !matches!(r.serving(eligible)?, Serving::Ready(_)) {
                return Ok((force, 0));
            }
            Ok((force, r.get(eligible)?.1))
        }))?;
        graph.add(Signal::derive(move |r| r.get(request).copied()))?;
        Ok(Self {
            graph,
            authority,
            changes,
            core: core.clone(),
        })
    }

    fn now(&self) -> Result<Tick, Error> {
        Tick::from_nanos(u128::from(self.core.config.clock.monotonic().nanos()))
            .ok_or_else(|| signal(worth_signal::Error::TimeOverflow))
    }

    fn settle<R, D>(
        &mut self,
        plan: PollPlan,
        evaluate: impl FnOnce() -> Result<Option<Frame<R, D>>, Error>,
    ) -> Result<Option<Frame<R, D>>, Error> {
        let work = Work::new(
            ExecutionRequestPolicy::Serial,
            ExecutionBudget::new(None, None),
            CancellationSource::new().token(),
        );
        let mut batch = Batch::new();
        let id = worth_relational::Error::Id;
        let stamp = self.graph.revision().next_commit().map_err(id)?;
        let generation = stamp.seq().get();
        if matches!(plan, PollPlan::Now) {
            batch.set(self.authority, (generation, 0));
        }
        // Registration is the first input to every temporal policy.
        if generation == 1 || matches!(plan, PollPlan::Paced { changed: true }) {
            batch.set(self.changes, (0, generation));
        }
        batch.advance_clock(self.now()?);
        self.graph.commit(stamp, batch).map_err(signal)?;
        let settled = self.graph.settle_eager(&work).map_err(signal)?;
        let [Command::Start {
            node,
            token,
            request,
            ..
        }] = settled.commands()
        else {
            return Ok(Some(Frame::Quiet));
        };
        let result = evaluate();
        // A suppressed, equal frame succeeded. A discarded disclosure did not.
        let mut done = Batch::new();
        let outcome = match &result {
            Ok(Some(_)) => Completion::Succeeded(*request),
            Ok(None) | Err(_) => {
                // Start backoff at failure unless the next poll must first
                // dispatch a gate that could have opened during the read.
                if self.graph.next_wake().is_none() {
                    done.advance_clock(self.now()?);
                }
                Completion::Failed
            }
        };
        done.complete(*node, token.clone(), outcome);
        self.graph
            .commit(stamp.next_commit().map_err(id)?, done)
            .map_err(signal)?;
        self.graph.settle_eager(&work).map_err(signal)?;
        result
    }
}

fn signal(error: worth_signal::Error) -> Error {
    worth_relational::Error::Signal(error).into()
}
