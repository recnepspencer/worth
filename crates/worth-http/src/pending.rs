//! Protocol requests that are answered off the reactor. One graph owns
//! what each request waits for: its start, deadline, withdrawal and answer.
use crate::{framing, router::protocol::WorkerHandler, server::Permit, Error, Worker};
use bytes::Bytes;
use http::request::Parts;
use mio::Waker;
use std::{num::NonZeroUsize, sync::Arc, time::Duration};
use worth_query_host::{
    AsyncPolicy, Batch, CancellationSource, CancellationToken, Command, CommitSeq, Completion,
    CompletionToken, ExecutionBudget, ExecutionRequestPolicy, Graph, NodeId, RecoveryEpoch,
    Serving, Signal, SignalError, Stamp, Tick, TickSpan, Timestamp, Work,
};

/// Enough for a few slow peers. More requests than this wait their turn
/// within their own deadline.
const HANDLERS: NonZeroUsize = NonZeroUsize::MIN.saturating_add(3);

/// One admitted request, ready for its handler.
pub(crate) struct Call {
    pub handle: Arc<WorkerHandler>,
    pub head: Parts,
    pub body: Bytes,
    pub now: Timestamp,
    pub close: bool,
}

impl Call {
    fn run(self, cancel: &CancellationToken) -> Answer {
        // The peer may have left while this call was queued.
        if cancel.is_cancelled() {
            return Answer::refused(&Error::Deadline);
        }
        (self.handle)(&self.head, self.body, self.now, cancel)
            .and_then(|reply| framing::respond(reply, self.close))
            .map_or_else(
                |e| Answer::refused(&e),
                |bytes| Answer {
                    bytes,
                    close: self.close,
                },
            )
    }
}

/// A framed reply, and whether the connection ends with it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Answer {
    pub bytes: Bytes,
    pub close: bool,
}

impl Answer {
    fn refused(e: &Error) -> Self {
        Self {
            bytes: framing::problem(e),
            close: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Exchange {
    Idle,
    Asked,
    Answered(Answer),
}

/// A connection's claim on its answer. Dropping it stops the handler's
/// token, whichever way the connection ended.
pub(crate) struct Pending {
    request: NodeId,
    asker: CancellationSource,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.asker.cancel();
    }
}

/// Reused by one asker after another, so the graph stops growing once it
/// holds as many lanes as requests ever waited together.
struct Lane {
    input: NodeId,
    request: NodeId,
    asker: Option<CancellationSource>,
}

/// The right to answer one attempt. Its permit is held until the reactor
/// takes the result back, so handlers that outlive their peers still count.
struct Ticket {
    request: NodeId,
    token: CompletionToken,
    _permit: Permit,
}

/// The protocol requests one reactor is waiting for.
pub(crate) struct Waiting {
    graph: Graph<u64, Exchange>,
    work: Work,
    lanes: Vec<Lane>,
    worker: Option<Worker<Ticket, Answer>>,
    waker: Arc<Waker>,
    capacity: NonZeroUsize,
    patience: TickSpan,
}

impl Waiting {
    pub fn new(waker: &Arc<Waker>, capacity: u32, patience: Duration) -> Self {
        let micros = i64::try_from(patience.as_micros()).unwrap_or(i64::MAX);
        Self {
            graph: Graph::new(),
            work: Work::new(
                ExecutionRequestPolicy::Serial,
                ExecutionBudget::new(None, None),
                CancellationSource::new().token(),
            ),
            lanes: Vec::new(),
            worker: None,
            waker: waker.clone(),
            capacity: usize::try_from(capacity)
                .ok()
                .and_then(NonZeroUsize::new)
                .unwrap_or(NonZeroUsize::MIN),
            patience: TickSpan::new(micros.unsigned_abs()).unwrap_or(TickSpan::ONE),
        }
    }

    /// Start a call on the worker. Its deadline runs from `call.now`.
    pub fn ask(&mut self, call: Call, permit: Permit) -> Result<Pending, Error> {
        let now = call.now.unix_micros();
        self.expire(now)?;
        let lane = self.free_lane()?;
        let (input, request) = (lane.input, lane.request);
        let asker = CancellationSource::new();
        lane.asker = Some(asker.clone());
        let cancel = asker.token();
        let pending = Pending { request, asker };
        let mut batch = at(now);
        batch.set(input, Exchange::Asked);
        let token = self
            .settle(batch)
            .map_err(|_| Error::Transport)?
            .ok_or(Error::Transport)?;
        let ticket = Ticket {
            request,
            token,
            _permit: permit,
        };
        self.worker()?.submit(ticket, move || call.run(&cancel))?;
        Ok(pending)
    }

    /// Expire and withdraw requests, then take in whatever the worker
    /// finished. The answer to a withdrawn or expired request is dropped.
    pub fn turn(&mut self, now: i64) -> Result<(), Error> {
        self.expire(now)?;
        while let Some(worker) = &mut self.worker
            && let Some((ticket, answer)) = worker.completed()?
        {
            // Only a panic returns nothing.
            let answer = answer.unwrap_or_else(|| Answer::refused(&Error::Transport));
            let answer = Completion::Succeeded(Exchange::Answered(answer));
            let mut batch = at(now);
            batch.complete(ticket.request, ticket.token, answer);
            match self.settle(batch) {
                Ok(_) | Err(SignalError::StaleAttempt { .. }) => {}
                Err(_) => return Err(Error::Transport),
            }
        }
        Ok(())
    }

    /// The answer, once there is one. `Deadline` means none will come.
    pub fn answer(&self, pending: &Pending) -> Result<Option<&Answer>, Error> {
        // Once expired, the lane may already serve someone else.
        if pending.asker.is_cancelled() {
            return Err(Error::Deadline);
        }
        match self.graph.serving(pending.request) {
            Ok(Serving::Ready(Exchange::Answered(answer))) => Ok(Some(answer)),
            Ok(Serving::Loading) => Ok(None),
            Ok(Serving::Failed) => Err(Error::Deadline),
            Ok(Serving::Ready(_) | Serving::StaleWhileRevalidating(_)) | Err(_) => {
                Err(Error::Transport)
            }
        }
    }

    /// When the earliest unanswered request expires.
    pub fn next_wake(&self) -> Option<i64> {
        let at = self.graph.next_wake()?;
        Some(i64::try_from(at.get()).unwrap_or(i64::MAX))
    }

    fn expire(&mut self, now: i64) -> Result<(), Error> {
        let mut batch = at(now);
        let mut due = self.next_wake().is_some_and(|at| at <= now);
        for lane in &mut self.lanes {
            if lane.asker.as_ref().is_some_and(|a| a.is_cancelled()) {
                lane.asker = None;
                batch.set(lane.input, Exchange::Idle);
                due = true;
            }
        }
        if due {
            self.settle(batch).map_err(|_| Error::Transport)?;
        }
        Ok(())
    }

    /// Commit and settle at once, so that an ended request and the next one
    /// on its lane are never seen as the same. Returns the attempt started.
    fn settle(
        &mut self,
        batch: Batch<u64, Exchange>,
    ) -> Result<Option<CompletionToken>, SignalError> {
        let seq = CommitSeq::new(self.graph.revision().seq().get() + 1);
        self.graph
            .commit(Stamp::new(RecoveryEpoch::FIRST, seq), batch)?;
        let mut started = None;
        for command in self.graph.settle_eager(&self.work)?.commands() {
            match command {
                Command::Start { token, .. } => started = Some(token.clone()),
                Command::Cancel { node, .. } => self
                    .lanes
                    .iter()
                    .filter(|lane| lane.request == *node)
                    .filter_map(|lane| lane.asker.as_ref())
                    .for_each(CancellationSource::time_out),
            }
        }
        Ok(started)
    }

    fn free_lane(&mut self) -> Result<&mut Lane, Error> {
        let free = self.lanes.iter().position(|lane| lane.asker.is_none());
        let index = match free {
            Some(index) => index,
            None => {
                let lane =
                    Lane::declare(&mut self.graph, self.patience).map_err(|_| Error::Transport)?;
                self.lanes.push(lane);
                self.lanes.len() - 1
            }
        };
        self.lanes.get_mut(index).ok_or(Error::Transport)
    }

    /// Most servers mount no such route, so the threads start on demand.
    fn worker(&mut self) -> Result<&mut Worker<Ticket, Answer>, Error> {
        match &mut self.worker {
            Some(worker) => Ok(worker),
            none => Ok(none.insert(Worker::new(
                "worth-http-route",
                HANDLERS,
                self.capacity,
                &self.waker,
                |_| false,
            )?)),
        }
    }
}

impl Lane {
    fn declare(graph: &mut Graph<u64, Exchange>, patience: TickSpan) -> Result<Self, SignalError> {
        let input = graph.add_input(Exchange::Idle)?;
        let policy = AsyncPolicy {
            timeout: Some(patience),
            ..AsyncPolicy::once()
        };
        let request = graph.add(
            Signal::<u64, Exchange>::request(policy, move |r| Ok(r.get(input)?.clone()))
                .when(input, |v| *v == Exchange::Asked),
        )?;
        // A request runs only while something reads it.
        graph.add(Signal::<u64, Exchange>::derive(move |r| {
            r.serving(request)?;
            Ok(Exchange::Idle)
        }))?;
        Ok(Self {
            input,
            request,
            asker: None,
        })
    }
}

fn at(now: i64) -> Batch<u64, Exchange> {
    let mut batch = Batch::new();
    batch.advance_clock(Tick::new(u64::try_from(now).unwrap_or(0)));
    batch
}
