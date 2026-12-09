//! The obligations of one graph's async nodes, keyed by node: each record,
//! the request and result beside it, who waits on it, and the commands the
//! host has not been told yet.

use std::collections::{BTreeMap, BTreeSet};

use crate::graph::NodeId;
use crate::obligation::policy::{AsyncPolicy, AttemptId};
use crate::obligation::record::{Effect, Event, Freshness, Phase, Record};
use crate::time::Tick;
use crate::Error;

/// What the host must do for an async node.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command<V> {
    /// Run `attempt` on `request` and report how it ended with
    /// [`Batch::complete`](crate::Batch::complete).
    Start {
        node: NodeId,
        attempt: AttemptId,
        request: V,
    },
    /// Stop `attempt`: nothing waits on it any more. Its completion, if one
    /// comes, will be refused.
    Cancel { node: NodeId, attempt: AttemptId },
}

/// How an attempt ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Completion<V> {
    Succeeded(V),
    Failed,
}

/// What an async node serves its readers now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Serving<'a, V> {
    /// Nothing may be served yet.
    Loading,
    /// The result for the current request.
    Ready(&'a V),
    /// The last result, stale, within its revalidation window.
    StaleWhileRevalidating(&'a V),
    /// Every try at the current request failed.
    Failed,
}

// v2-guard: plain-data
/// One async node's obligation as plain data, for persistence or transfer.
/// Its policy is the node's own and is not part of it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObligationParts<V> {
    pub node: NodeId,
    pub phase: Phase,
    /// The id the next attempt takes.
    pub next_attempt: u64,
    /// The nodes waiting on the result.
    pub waiters: Vec<NodeId>,
    /// The request attempts run on.
    pub request: Option<V>,
    /// The last result published.
    pub result: Option<V>,
    /// When the result went stale, if it has.
    pub stale_since: Option<Tick>,
    /// An invalidation arrived during an attempt allowed to finish.
    pub rerun: bool,
}

/// Which [`Serving`] an async node is in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum View {
    Loading,
    Ready,
    Stale,
    Failed,
}

#[derive(Clone)]
pub(crate) struct Obligation<V> {
    pub(crate) record: Record,
    pub(crate) request: Option<V>,
    pub(crate) result: Option<V>,
    /// What readers were last served.
    pub(crate) view: View,
}

impl<V> Obligation<V> {
    /// What may be served at `now`: a failure is the current request's,
    /// since a changed request leaves `Failed`.
    pub(crate) fn view_at(&self, now: Tick) -> View {
        match self.record.freshness(now) {
            Freshness::Fresh => View::Ready,
            Freshness::Stale => View::Stale,
            Freshness::Nothing if matches!(self.record.phase, Phase::Failed { .. }) => View::Failed,
            Freshness::Nothing => View::Loading,
        }
    }
}

/// Every async node's obligation in one graph.
#[derive(Clone)]
pub(crate) struct ObligationTable<V> {
    entries: BTreeMap<usize, Obligation<V>>,
    /// For each waiter, the async nodes it waits on.
    awaiting: BTreeMap<usize, BTreeSet<usize>>,
    /// Commands not reported yet, in the order they arose.
    outbox: Vec<Command<V>>,
    /// Restored waiters whose waits have not settled since.
    unconfirmed: BTreeSet<usize>,
}

impl<V: Clone> ObligationTable<V> {
    pub(crate) fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            awaiting: BTreeMap::new(),
            outbox: Vec::new(),
            unconfirmed: BTreeSet::new(),
        }
    }

    pub(crate) fn register(&mut self, node: usize, policy: AsyncPolicy) {
        let obligation = Obligation {
            record: Record::new(policy),
            request: None,
            result: None,
            view: View::Loading,
        };
        self.entries.insert(node, obligation);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether commands wait to be reported.
    pub(crate) fn owes_commands(&self) -> bool {
        !self.outbox.is_empty()
    }

    pub(crate) fn get(&self, node: usize) -> Option<&Obligation<V>> {
        self.entries.get(&node)
    }

    pub(crate) fn get_mut(&mut self, node: usize) -> Option<&mut Obligation<V>> {
        self.entries.get_mut(&node)
    }

    /// Records that `waiter`'s waits are settled.
    pub(crate) fn confirm(&mut self, waiter: usize) {
        self.unconfirmed.remove(&waiter);
    }

    /// Restored waiters whose waits have not settled since, taken.
    pub(crate) fn unconfirmed(&mut self) -> BTreeSet<usize> {
        std::mem::take(&mut self.unconfirmed)
    }

    /// The async nodes `waiter` waits on.
    pub(crate) fn awaited_by(&self, waiter: usize) -> BTreeSet<usize> {
        self.awaiting.get(&waiter).cloned().unwrap_or_default()
    }

    /// Applies `event` to the obligation of `node` at `now`.
    pub(crate) fn step(&mut self, node: usize, event: Event, now: Tick) {
        let Some(obligation) = self.entries.get(&node) else {
            return;
        };
        let (record, effects) = obligation.record.step(event, now);
        match event {
            Event::Await { waiter } => {
                self.awaiting.entry(waiter).or_default().insert(node);
            }
            Event::Release { waiter } => self.forget(waiter, node),
            Event::Invalidate | Event::Elapse => {}
        }
        self.install(node, record, effects);
    }

    /// Applies the end of `attempt` at `now`. A refused completion changes
    /// nothing.
    pub(crate) fn complete<E>(
        &mut self,
        node: usize,
        attempt: AttemptId,
        completion: Completion<V>,
        now: Tick,
    ) -> Result<(), Error<E>> {
        let obligation = self.entries.get(&node).ok_or(Error::NotAsync {
            node: NodeId::new(node),
        })?;
        let succeeded = matches!(completion, Completion::Succeeded(_));
        let (record, effects) = obligation.record.complete(attempt, succeeded, now)?;
        // An attempt that ended needs no start, reported or not.
        let id = NodeId::new(node);
        self.outbox.retain(|command| {
            !matches!(command, Command::Start { node, attempt: started, .. }
                if *node == id && *started == attempt)
        });
        if let (Completion::Succeeded(result), Some(obligation)) =
            (completion, self.entries.get_mut(&node))
        {
            obligation.result = Some(result);
        }
        self.install(node, record, effects);
        Ok(())
    }

    fn forget(&mut self, waiter: usize, node: usize) {
        if let Some(nodes) = self.awaiting.get_mut(&waiter) {
            nodes.remove(&node);
            if nodes.is_empty() {
                self.awaiting.remove(&waiter);
            }
        }
    }

    fn install(&mut self, node: usize, record: Record, effects: Vec<Effect>) {
        debug_assert!(
            record.is_consistent(),
            "a transition left an inconsistent record"
        );
        let Some(obligation) = self.entries.get_mut(&node) else {
            return;
        };
        obligation.record = record;
        let id = NodeId::new(node);
        for effect in effects {
            match effect {
                // Every start has waiters, and waiters only while a request exists.
                Effect::Start(attempt) => {
                    if let Some(request) = obligation.request.clone() {
                        self.outbox.push(Command::Start {
                            node: id,
                            attempt,
                            request,
                        });
                    }
                }
                // An attempt the host was never told to start needs no cancel.
                Effect::Abort(attempt) => {
                    let unsent = self.outbox.iter().position(|command| {
                        matches!(command, Command::Start { node, attempt: started, .. }
                            if *node == id && *started == attempt)
                    });
                    match unsent {
                        Some(at) => {
                            self.outbox.remove(at);
                        }
                        None => self.outbox.push(Command::Cancel { node: id, attempt }),
                    }
                }
            }
        }
    }

    /// Asserts that only nodes `derived` accepts wait, only on obligations
    /// with a request, and that the index of who waits on what agrees.
    pub(crate) fn assert_waiters(&self, derived: impl Fn(usize) -> bool) {
        let mut pairs = 0;
        for (node, obligation) in &self.entries {
            let waiters = &obligation.record.waiters;
            assert!(obligation.request.is_some() || waiters.is_empty());
            for waiter in waiters {
                assert!(derived(*waiter), "node {waiter} waits but is not derived");
                assert!(self
                    .awaiting
                    .get(waiter)
                    .is_some_and(|nodes| nodes.contains(node)));
                pairs += 1;
            }
        }
        assert_eq!(
            pairs,
            self.awaiting.values().map(BTreeSet::len).sum::<usize>()
        );
    }

    pub(crate) fn take_commands(&mut self) -> Vec<Command<V>> {
        std::mem::take(&mut self.outbox)
    }

    pub(crate) fn export(&self) -> Vec<ObligationParts<V>> {
        self.entries
            .iter()
            .map(|(node, obligation)| {
                let record = &obligation.record;
                ObligationParts {
                    node: NodeId::new(*node),
                    phase: record.phase,
                    next_attempt: record.next_attempt,
                    waiters: record.waiters.iter().map(|w| NodeId::new(*w)).collect(),
                    request: obligation.request.clone(),
                    result: obligation.result.clone(),
                    stale_since: record.stale_since,
                    rerun: record.rerun,
                }
            })
            .collect()
    }

    /// The most attempts a hydrated record may have issued. Far below
    /// `u64::MAX`, so a restored obligation can never run out of attempt
    /// ids however many attempts it starts after.
    pub(crate) const HYDRATION_ATTEMPT_CEILING: u64 = u64::MAX / 2;

    /// The record `part` describes under its node's policy, refused if no
    /// sequence of transitions could have produced it or it has issued
    /// more than [`Self::HYDRATION_ATTEMPT_CEILING`] attempts.
    pub(crate) fn restored<E>(&self, part: &ObligationParts<V>) -> Result<Record, Error<E>> {
        let node = part.node;
        let obligation = self
            .entries
            .get(&node.index())
            .ok_or(Error::NotAsync { node })?;
        let waiters: BTreeSet<usize> = part.waiters.iter().map(|w| w.index()).collect();
        let record = Record {
            policy: obligation.record.policy,
            phase: part.phase,
            next_attempt: part.next_attempt,
            published: part.result.is_some(),
            stale_since: part.stale_since,
            rerun: part.rerun,
            waiters,
        };
        let starts_need_request = part.request.is_some() || record.waiters.is_empty();
        if part.next_attempt > Self::HYDRATION_ATTEMPT_CEILING
            || record.waiters.len() != part.waiters.len()
            || record.waiters.contains(&node.index())
            || !starts_need_request
            || !record.is_consistent()
        {
            return Err(Error::InvalidRecord { node });
        }
        Ok(record)
    }

    /// Replaces the obligation of `part`'s node with `record` and the
    /// request and result `part` carries.
    pub(crate) fn restore(&mut self, part: ObligationParts<V>, record: Record) {
        let node = part.node.index();
        let Some(obligation) = self.entries.get_mut(&node) else {
            return;
        };
        let old = std::mem::replace(&mut obligation.record, record);
        // Commands not yet reported were for attempts the record forgot.
        let id = part.node;
        self.outbox.retain(|command| match command {
            Command::Start { node, .. } | Command::Cancel { node, .. } => *node != id,
        });
        obligation.request = part.request;
        obligation.result = part.result;
        let new = obligation.record.waiters.clone();
        for waiter in old.waiters {
            self.forget(waiter, node);
        }
        for waiter in new {
            self.awaiting.entry(waiter).or_default().insert(node);
            self.unconfirmed.insert(waiter);
        }
    }
}
