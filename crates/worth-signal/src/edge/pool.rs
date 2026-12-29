//! Requests answered off the asker's thread, each within its own timeout.
//! One graph owns what each request waits for: its start, deadline,
//! withdrawal and answer. Lanes are reused, so the graph stops growing
//! once it holds as many lanes as requests ever waited together.

mod latest;
pub use latest::{JobEnd, JobStanding, JobTicket, LatestJob};

use worth_exec::{CancellationSource, CancellationToken};

use super::EdgeGraph;
use crate::graph::{
    AsyncPolicy, Batch, Command, Completion, CompletionToken, GraphValue, NodeId, Serving, Signal,
};
use crate::{Error, Tick, TickSpan};

#[derive(Clone, Debug, PartialEq)]
enum Exchange<V> {
    Idle,
    Asked,
    Answered(V),
}

/// An asker's claim on its answer. Dropping it cancels the answerer's
/// token at once and frees its lane at the next
/// [`ObligationPool::advance`], whichever way the asker ended.
pub struct Obligation {
    request: NodeId,
    asker: CancellationSource,
}

impl Drop for Obligation {
    fn drop(&mut self) {
        self.asker.cancel();
    }
}

/// The right to answer one attempt, once. An answer to an attempt that
/// timed out or was withdrawn is dropped, so it can never reach the
/// lane's next asker.
pub struct ObligationTicket {
    request: NodeId,
    token: CompletionToken,
}

struct Lane {
    input: NodeId,
    request: NodeId,
    asker: Option<CancellationSource>,
}

/// Concurrent transient requests, each timed out `timeout` after it was
/// asked, or waiting until answered or withdrawn when `timeout` is `None`.
/// The pool holds no durable state: it only decides when an asker stops
/// waiting and whose answer still counts.
pub struct ObligationPool<V: GraphValue> {
    graph: EdgeGraph<Exchange<V>>,
    lanes: Vec<Lane>,
    timeout: Option<TickSpan>,
}

impl<V: GraphValue> ObligationPool<V> {
    pub fn new(timeout: Option<TickSpan>) -> Self {
        Self {
            graph: EdgeGraph::new(),
            lanes: Vec::new(),
            timeout,
        }
    }

    /// Asks at `now`. The asker keeps the [`Obligation`]; the answerer
    /// takes the ticket and watches the token, which is cancelled when the
    /// asker leaves and timed out when the request expires.
    pub fn ask(
        &mut self,
        now: Tick,
    ) -> Result<(Obligation, ObligationTicket, CancellationToken), Error> {
        self.advance(now)?;
        let index = self.free_lane()?;
        let lane = self.lanes.get_mut(index).ok_or(Error::AttemptExhausted)?;
        let (input, request) = (lane.input, lane.request);
        let asker = CancellationSource::new();
        lane.asker = Some(asker.clone());
        let cancel = asker.token();
        // Dropped on refusal, the claim frees its lane again.
        let obligation = Obligation { request, asker };
        let mut batch = self.at(now);
        batch.set(input, Exchange::Asked);
        let token = self.settle(batch)?.ok_or(Error::AttemptExhausted)?;
        Ok((obligation, ObligationTicket { request, token }, cancel))
    }

    /// Lands the answer `ticket` names at `now`. An answer to an attempt
    /// the pool has moved past is dropped, not refused.
    pub fn complete(
        &mut self,
        now: Tick,
        ticket: ObligationTicket,
        answer: Completion<V>,
    ) -> Result<(), Error> {
        let answer = match answer {
            Completion::Succeeded(value) => Completion::Succeeded(Exchange::Answered(value)),
            Completion::Failed => Completion::Failed,
        };
        let mut batch = self.at(now);
        batch.complete(ticket.request, ticket.token, answer);
        match self.settle(batch) {
            Ok(_) | Err(Error::StaleAttempt { .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Expires every request whose timeout passed by `now`, timing out its
    /// token, and frees the lane of every asker that left.
    pub fn advance(&mut self, now: Tick) -> Result<(), Error> {
        let now = now.max(self.graph.clock());
        let mut batch = self.at(now);
        let mut due = self.graph.next_wake().is_some_and(|at| at <= now);
        for lane in &mut self.lanes {
            if lane
                .asker
                .as_ref()
                .is_some_and(CancellationSource::is_cancelled)
            {
                lane.asker = None;
                batch.set(lane.input, Exchange::Idle);
                due = true;
            }
        }
        if due {
            self.settle(batch)?;
        }
        Ok(())
    }

    /// The answer, once there is one. [`Serving::Failed`] means none will
    /// come: the request timed out, or failed.
    pub fn serving(&self, obligation: &Obligation) -> Result<Serving<'_, V>, Error> {
        // Once expired, the lane may already serve someone else.
        if obligation.asker.is_cancelled() {
            return Ok(Serving::Failed);
        }
        Ok(match self.graph.serving(obligation.request)? {
            Serving::Ready(Exchange::Answered(answer)) => Serving::Ready(answer),
            Serving::Loading => Serving::Loading,
            Serving::Failed
            | Serving::Ready(Exchange::Idle | Exchange::Asked)
            | Serving::StaleWhileRevalidating(_) => Serving::Failed,
        })
    }

    /// When the earliest unanswered request expires.
    pub fn next_wake(&self) -> Option<Tick> {
        self.graph.next_wake()
    }

    /// A batch at `now`, or at the pool's clock if `now` lags it.
    fn at(&self, now: Tick) -> Batch<u64, Exchange<V>> {
        let mut batch = Batch::new();
        batch.advance_clock(now.max(self.graph.clock()));
        batch
    }

    /// Commits and settles at once, so that an ended request and the next
    /// one on its lane are never seen as the same. Returns the attempt
    /// started.
    fn settle(&mut self, batch: Batch<u64, Exchange<V>>) -> Result<Option<CompletionToken>, Error> {
        let mut started = None;
        for command in self.graph.commit_and_settle(batch)?.commands() {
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

    fn free_lane(&mut self) -> Result<usize, Error> {
        if let Some(index) = self.lanes.iter().position(|lane| lane.asker.is_none()) {
            return Ok(index);
        }
        let input = self.graph.add_input(Exchange::Idle)?;
        let policy = AsyncPolicy {
            timeout: self.timeout,
            ..AsyncPolicy::once()
        };
        let request = Signal::request(policy, move |reads| reads.get(input).cloned())
            .when(input, |exchange| matches!(exchange, Exchange::Asked));
        let request = self.graph.add_demanded(request)?;
        self.lanes.push(Lane {
            input,
            request,
            asker: None,
        });
        Ok(self.lanes.len() - 1)
    }
}
