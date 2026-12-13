//! A disclosed change and an authority change are separate inputs to one
//! request. Only the former is paced. A newer authority observation always
//! wins, including while an earlier change is waiting or being retried.

use std::sync::{Arc, Mutex};
use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_signal::{
    AsyncPolicy, Backoff, Batch, Command, Completion, Graph, NodeId, Phase, RetryLimit,
    RetryPolicy, Serving, Signal, Tick, TickSpan,
};

use super::{Frame, Pace};
use crate::{home::Core, kernel::PollPlan, Error};

pub(super) struct Demand {
    pace: Pace,
    active: Mutex<Option<Box<Refresh>>>,
}

// The authority input pairs its generation with the paced change it has
// disclosed. None keeps the same forced request live through backoff.
type Version = (u64, Option<u64>);

const MAX_BACKOFF_MICROS: u64 = 1_000_000;

struct Refresh {
    core: Arc<Core>,
    graph: Graph<u64, Version>,
    eligible: NodeId,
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

    pub(super) fn awaiting_authority(&self) -> Result<bool, Error> {
        self.active
            .lock()?
            .as_ref()
            .map_or(Ok(false), |r| r.awaiting_authority())
    }

    pub(super) fn next_wake(&self) -> Option<Tick> {
        self.active.lock().ok()?.as_ref()?.checked_wake().ok()?
    }

    pub(super) fn deadline(&self) -> Option<i64> {
        let (wake, core) = {
            let active = self.active.lock().ok()?;
            let refresh = active.as_ref()?;
            (refresh.checked_wake().ok()??, refresh.core.clone())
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
        // Keep failed authority demand even if its retry cannot be armed.
        let wake = refresh.checked_wake();
        // Immediate pages have no temporal history. Retain their graph only
        // during backoff, never per idle socket.
        if self.pace.0.is_some() || refresh.graph.next_wake().is_some() {
            *self.active.lock()? = Some(refresh);
        }
        match (result, wake?) {
            (Ok(None | Some(Frame::Quiet)), Some(until)) => Ok(Frame::Pending { until }),
            (Err(error), Some(until)) if error.spec().retryable => Ok(Frame::Pending { until }),
            (result, _) => Ok(result?.unwrap_or(Frame::Quiet)),
        }
    }
}

impl Refresh {
    fn new(core: &Arc<Core>, pace: Pace) -> Result<Self, worth_signal::Error> {
        let mut graph = Graph::new();
        let authority = graph.add_input((0, Some(0)))?;
        let changes = graph.add_input((0, None))?;
        let changed = Signal::<u64, Version>::derive(move |r| r.get(changes).copied())
            .when(changes, |n| n.0 != 0);
        let eligible = graph.add(match pace.0 {
            Some(time) => changed.pace(time),
            None => changed,
        })?;
        let policy = AsyncPolicy {
            retry: RetryPolicy {
                limit: RetryLimit::WhileDemanded,
                backoff: Backoff::Exponential {
                    initial: TickSpan::new(1_000).ok_or(worth_signal::Error::TimeOverflow)?,
                    cap: TickSpan::new(MAX_BACKOFF_MICROS)
                        .ok_or(worth_signal::Error::TimeOverflow)?,
                },
            },
            ..AsyncPolicy::once()
        };
        // A gate opening during a failed forced read cannot supersede
        // its backoff. Once disclosed, only a later edge starts new work.
        let request = graph.add(Signal::<u64, Version>::request(policy, move |r| {
            let &(force, covered) = r.get(authority)?;
            let Some(covered) = covered else {
                return Ok((force, None));
            };
            let current = r.get(changes)?.0;
            if current <= covered
                || (current <= force && !matches!(r.serving(eligible)?, Serving::Ready(_)))
            {
                return Ok((force, None));
            }
            Ok((force, Some(r.get(eligible)?.0)))
        }))?;
        graph.add(Signal::derive(move |r| r.get(request).copied()))?;
        Ok(Self {
            graph,
            eligible,
            authority,
            changes,
            core: core.clone(),
        })
    }

    fn awaiting_authority(&self) -> Result<bool, Error> {
        Ok(matches!(
            self.graph.peek(self.authority).map_err(signal)?,
            Some((_, None))
        ))
    }

    fn checked_wake(&self) -> Result<Option<Tick>, Error> {
        let wake = self.graph.next_wake();
        if let Some(tick) = wake {
            check_native(tick)?;
            // A reachable gate can mask an unreachable retry only within
            // one maximum backoff of the native clock limit.
            if tick.get() > u64::MAX / 1_000 - MAX_BACKOFF_MICROS {
                for obligation in self.graph.export_obligations() {
                    if let Phase::Backoff { retry_at, .. } = obligation.phase {
                        check_native(retry_at)?;
                    }
                }
            }
        }
        Ok(wake)
    }

    fn now(&self) -> Result<Tick, Error> {
        Tick::from_nanos(u128::from(self.core.config.clock.monotonic().nanos()))
            .ok_or_else(|| signal(worth_signal::Error::TimeOverflow))
    }

    fn observations(&self, plan: PollPlan, generation: u64) -> Result<Batch<u64, Version>, Error> {
        let mut batch = Batch::new();
        let changed = match plan {
            PollPlan::Now => {
                batch.set(self.authority, (generation, None));
                self.awaiting_authority()?
            }
            PollPlan::Paced { changed } => changed,
        };
        if generation == 1 || changed {
            batch.set(self.changes, (generation, None));
        }
        batch.advance_clock(self.now()?);
        Ok(batch)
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
        let id = worth_relational::Error::Id;
        let stamp = self.graph.revision().next_commit().map_err(id)?;
        let batch = self.observations(plan, stamp.seq().get())?;
        self.graph.commit(stamp, batch).map_err(signal)?;
        let settled = self.graph.settle_eager(&work).map_err(signal)?;
        // Validate native reachability before the evaluator publishes rows.
        self.checked_wake()?;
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
            Ok(Some(_)) => {
                if request.1.is_none() {
                    let covered = if let Serving::Ready(value) =
                        self.graph.serving(self.eligible).map_err(signal)?
                    {
                        value.0
                    } else {
                        0
                    };
                    done.set(self.authority, (request.0, Some(covered)));
                }
                Completion::Succeeded(*request)
            }
            Ok(None) | Err(_) => {
                done.advance_clock(self.now()?);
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

fn check_native(tick: Tick) -> Result<(), Error> {
    tick.wake_nanos(0)
        .map(drop)
        .ok_or_else(|| signal(worth_signal::Error::TimeOverflow))
}

fn signal(error: worth_signal::Error) -> Error {
    worth_relational::Error::Signal(error).into()
}
