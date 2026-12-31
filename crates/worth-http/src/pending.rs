//! Protocol requests that are answered off the reactor. One obligation
//! pool owns what each request waits for: its start, deadline,
//! withdrawal and answer.
use crate::{framing, router::protocol::WorkerHandler, server::Permit};
use crate::{Error, Worker};
use bytes::Bytes;
use http::request::Parts;
use mio::Waker;
use std::{num::NonZeroUsize, sync::Arc, time::Duration};
use worth_query_decl::Timestamp;
use worth_query_host::CancellationToken;
use worth_signal::{
    Completion, Obligation, ObligationPool, ObligationTicket, Serving, Tick, TickSpan,
};

fn try_tick_of(instant: Timestamp) -> Option<Tick> {
    u64::try_from(instant.unix_micros()).ok().map(Tick::new)
}

fn timestamp_of(tick: Tick) -> Timestamp {
    tick.ceiling()
        .and_then(|at| i64::try_from(at.get()).ok())
        .map_or(Timestamp::MAX, Timestamp::from_unix_micros)
}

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

/// The right to answer one attempt. Its permit is held until the reactor
/// takes the result back, so handlers that outlive their peers still count.
struct Ticket {
    ticket: ObligationTicket,
    _permit: Permit,
}

/// The protocol requests one reactor is waiting for. A connection holds
/// its request's [`Obligation`]: dropping it stops the handler's token,
/// whichever way the connection ended.
pub(crate) struct Waiting {
    pool: ObligationPool<Answer>,
    worker: Option<Worker<Ticket, Answer>>,
    waker: Arc<Waker>,
    capacity: NonZeroUsize,
    handlers: NonZeroUsize,
}

impl Waiting {
    pub fn new(waker: &Arc<Waker>, limits: crate::HttpLimits) -> Result<Self, Error> {
        let capacity = usize::try_from(limits.max_concurrent_requests)
            .ok()
            .and_then(NonZeroUsize::new)
            .ok_or(Error::Configuration)?;
        let handlers = NonZeroUsize::new(limits.protocol_handlers).ok_or(Error::Configuration)?;
        Ok(Self {
            pool: ObligationPool::new(timeout(limits.read_timeout)),
            worker: None,
            waker: waker.clone(),
            capacity,
            handlers: handlers.min(capacity),
        })
    }

    /// Start a call on the worker. Its deadline runs from `call.now`.
    pub fn ask(&mut self, call: Call, permit: Permit) -> Result<Obligation, Error> {
        let now = try_tick_of(call.now).ok_or(Error::Transport)?;
        let asked = self.pool.ask(now).map_err(|_| Error::Transport)?;
        let (pending, ticket, cancel) = asked;
        let ticket = Ticket {
            ticket,
            _permit: permit,
        };
        self.worker()?.submit(ticket, move || call.run(&cancel))?;
        Ok(pending)
    }

    /// Expire and withdraw requests, then take in whatever the worker
    /// finished. The answer to a withdrawn or expired request is dropped.
    pub fn turn(&mut self, now: Timestamp) -> Result<(), Error> {
        let now = try_tick_of(now).ok_or(Error::Transport)?;
        self.pool.advance(now).map_err(|_| Error::Transport)?;
        while let Some(worker) = &mut self.worker
            && let Some((ticket, answer)) = worker.completed()?
        {
            // Only a panic returns nothing.
            let answer = answer.unwrap_or_else(|| Answer::refused(&Error::Transport));
            let answer = Completion::Succeeded(answer);
            let landed = self.pool.complete(now, ticket.ticket, answer);
            landed.map_err(|_| Error::Transport)?;
        }
        Ok(())
    }

    /// The answer, once there is one. `Deadline` means none will come.
    pub fn answer(&self, pending: &Obligation) -> Result<Option<&Answer>, Error> {
        match self.pool.serving(pending) {
            Ok(Serving::Ready(answer)) => Ok(Some(answer)),
            Ok(Serving::Loading) => Ok(None),
            Ok(Serving::Failed) => Err(Error::Deadline),
            Ok(Serving::StaleWhileRevalidating(_)) | Err(_) => Err(Error::Transport),
        }
    }

    /// When the earliest unanswered request expires.
    pub fn next_wake(&self) -> Option<Timestamp> {
        self.pool.next_wake().map(timestamp_of)
    }

    /// Most servers mount no such route, so the threads start on demand.
    fn worker(&mut self) -> Result<&mut Worker<Ticket, Answer>, Error> {
        match &mut self.worker {
            Some(worker) => Ok(worker),
            none => Ok(none.insert(Worker::new(
                "worth-http-route",
                self.handlers,
                self.capacity,
                &self.waker,
                |_| false,
            )?)),
        }
    }
}

/// How long a request waits for its handler. Zero patience still waits one
/// tick. Patience past `i64::MAX` microseconds outlasts every wall
/// timestamp, so it never times out, like a connection deadline that
/// saturates at [`Timestamp::MAX`]. Every other span ends at a tick no
/// non-negative timestamp can overflow.
fn timeout(patience: Duration) -> Option<TickSpan> {
    if patience.is_zero() {
        return Some(TickSpan::ONE);
    }
    TickSpan::from_duration_ceil(patience).filter(|span| i64::try_from(span.get()).is_ok())
}
