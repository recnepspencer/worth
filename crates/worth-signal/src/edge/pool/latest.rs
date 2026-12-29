//! A single asker's current question. The pool owns attempt identity,
//! cancellation and completion, including late replies after lane reuse.
use super::{Obligation, ObligationPool, ObligationTicket};
use crate::{Completion, Error, GraphValue, Serving, Tick};
use worth_exec::{CancellationToken, ExecutionStop};

/// Consumed by the one worker reporting an end.
pub struct JobTicket(ObligationTicket);

#[derive(Clone, Debug, PartialEq)]
pub enum JobEnd<V> {
    Answered(V),
    Stopped(ExecutionStop),
    Failed,
}

#[derive(Debug, PartialEq)]
pub enum JobStanding<'a, V> {
    Running,
    Answered(&'a V),
    Stopped(ExecutionStop),
    Failed,
}

/// Only the current question has a standing, retained until replaced or withdrawn.
pub struct LatestJob<K, V: GraphValue> {
    pool: ObligationPool<JobEnd<V>>,
    current: Option<(K, Obligation)>,
}

impl<K, V: GraphValue> Default for LatestJob<K, V> {
    fn default() -> Self {
        Self {
            pool: ObligationPool::new(None),
            current: None,
        }
    }
}

impl<K: Eq, V: GraphValue> LatestJob<K, V> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Launch once per key, even if the previous launch failed.
    pub fn want<E: From<Error>>(
        &mut self,
        now: Tick,
        key: K,
        start: impl FnOnce(JobTicket, CancellationToken) -> Result<(), E>,
    ) -> Result<(), E> {
        if self
            .current
            .as_ref()
            .is_some_and(|(asked, _)| *asked == key)
        {
            return Ok(());
        }
        self.withdraw();
        let (claim, ticket, stop) = self.pool.ask(now)?;
        let (_, claim) = self.current.insert((key, claim));
        // Keep a completion only until launch succeeds. Even a ticket
        // retained by a failing launcher cannot overwrite this failure.
        let launch = JobTicket(ObligationTicket {
            request: ticket.request,
            token: ticket.token.clone(),
        });
        if let Err(error) = start(launch, stop) {
            claim.asker.cancel();
            self.pool.complete(now, ticket, Completion::Failed)?;
            return Err(error);
        }
        Ok(())
    }

    /// Retry explicitly, cancelling any running attempt first.
    pub fn again<E: From<Error>>(
        &mut self,
        now: Tick,
        start: impl FnOnce(JobTicket, CancellationToken) -> Result<(), E>,
    ) -> Result<(), E> {
        let Some((key, claim)) = self.current.take() else {
            return Ok(());
        };
        drop(claim);
        self.want(now, key, start)
    }

    pub fn withdraw(&mut self) {
        self.current = None;
    }

    pub fn finish(&mut self, now: Tick, ticket: JobTicket, end: JobEnd<V>) -> Result<(), Error> {
        self.pool
            .complete(now, ticket.0, Completion::Succeeded(end))
    }

    pub fn standing(&self) -> Result<Option<(&K, JobStanding<'_, V>)>, Error> {
        let Some((key, claim)) = &self.current else {
            return Ok(None);
        };
        let state = match self.pool.serving(claim)? {
            Serving::Loading => JobStanding::Running,
            Serving::Ready(JobEnd::Answered(v)) => JobStanding::Answered(v),
            Serving::Ready(JobEnd::Stopped(reason)) => JobStanding::Stopped(*reason),
            Serving::Ready(JobEnd::Failed)
            | Serving::Failed
            | Serving::StaleWhileRevalidating(_) => JobStanding::Failed,
        };
        Ok(Some((key, state)))
    }
}
