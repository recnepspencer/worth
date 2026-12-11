//! The obligations of one graph's async nodes, keyed by node: each record,
//! the request and result beside it, who waits on it, and the commands the
//! host has not been told yet. Obligations and waits live in persistent
//! trees, so a fork, or a settlement's savepoint, shares them whole and
//! a change copies only the path to the obligation it touches.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_ptree::{Count, Edit, HeapNodeStore, PTree};

use crate::graph::obligation::policy::{AsyncPolicy, AttemptId};
use crate::graph::obligation::record::{Effect, Event, Freshness, Phase, Record};
use crate::graph::NodeId;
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
    pub(crate) id: NodeId,
    pub(crate) record: Record,
    pub(crate) request: Option<V>,
    pub(crate) result: Option<V>,
    /// What readers were last served.
    pub(crate) view: View,
}

impl<V> Obligation<V> {
    /// What may be served at `now`: a failure is the current request's,
    /// since a changed request leaves `Failed`.
    pub(in crate::graph) fn view_at(&self, now: Tick) -> View {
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
    pub(super) entries: PTree<usize, Arc<Obligation<V>>, Count>,
    /// For each waiter, the async nodes it waits on.
    pub(super) awaiting: PTree<usize, Arc<BTreeSet<usize>>, Count>,
    /// Commands not reported yet, in the order they arose.
    pub(super) outbox: Vec<Command<V>>,
    /// Restored waiters whose waits have not settled since.
    pub(super) unconfirmed: BTreeSet<usize>,
}

impl<V: Clone> ObligationTable<V> {
    pub(crate) fn new() -> Self {
        Self {
            entries: PTree::new(HeapNodeStore::new()),
            awaiting: PTree::new(HeapNodeStore::new()),
            outbox: Vec::new(),
            unconfirmed: BTreeSet::new(),
        }
    }

    pub(in crate::graph) fn register(&mut self, id: NodeId, policy: AsyncPolicy) {
        let obligation = Obligation {
            id,
            record: Record::new(policy),
            request: None,
            result: None,
            view: View::Loading,
        };
        self.put(id.index(), obligation);
    }

    /// Drops the obligation of `node`, a node leaving the graph: nothing
    /// waits on it any more, its unreported commands are dropped, and an
    /// attempt the host was told to start is cancelled.
    pub(in crate::graph) fn unregister(&mut self, node: usize) {
        let Some(obligation) = self.get(node) else {
            return;
        };
        for waiter in &obligation.record.waiters {
            self.forget(*waiter, node);
        }
        let id = obligation.id;
        let unsent = |attempt: AttemptId| {
            move |command: &Command<V>| {
                matches!(command, Command::Start { node, attempt: started, .. }
                    if *node == id && *started == attempt)
            }
        };
        let cancel = match obligation.record.phase {
            Phase::Running { attempt, .. } if !self.outbox.iter().any(unsent(attempt)) => {
                Some(attempt)
            }
            Phase::Idle
            | Phase::Running { .. }
            | Phase::Backoff { .. }
            | Phase::Ready
            | Phase::Failed { .. }
            | Phase::Cancelled => None,
        };
        self.outbox.retain(|command| match command {
            Command::Start { node, .. } | Command::Cancel { node, .. } => *node != id,
        });
        if let Some(attempt) = cancel {
            self.outbox.push(Command::Cancel { node: id, attempt });
        }
        let Ok(removed) = self.entries.edit_batch([Edit::Remove(node)]);
        self.entries = removed;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether commands wait to be reported.
    pub(in crate::graph) fn owes_commands(&self) -> bool {
        !self.outbox.is_empty()
    }

    /// The obligation of `node`, shared with the table.
    pub(crate) fn get(&self, node: usize) -> Option<Arc<Obligation<V>>> {
        let Ok(found) = self.entries.get(&node);
        found.map(|obligation| Arc::clone(&obligation))
    }

    /// Changes the obligation of `node` through `change`, if it has one.
    pub(crate) fn update<T>(
        &mut self,
        node: usize,
        change: impl FnOnce(&mut Obligation<V>) -> T,
    ) -> Option<T> {
        let shared = self.get(node)?;
        let mut obligation = Obligation::clone(&shared);
        let changed = change(&mut obligation);
        self.put(node, obligation);
        Some(changed)
    }

    fn put(&mut self, node: usize, obligation: Obligation<V>) {
        let Ok(put) = self.entries.insert(node, Arc::new(obligation));
        self.entries = put;
    }

    /// Records that `waiter`'s waits are settled.
    pub(in crate::graph) fn confirm(&mut self, waiter: usize) {
        self.unconfirmed.remove(&waiter);
    }

    /// Restored waiters whose waits have not settled since, taken.
    pub(crate) fn unconfirmed(&mut self) -> BTreeSet<usize> {
        std::mem::take(&mut self.unconfirmed)
    }

    /// The async nodes `waiter` waits on.
    pub(in crate::graph) fn awaited_by(&self, waiter: usize) -> BTreeSet<usize> {
        let Ok(found) = self.awaiting.get(&waiter);
        found
            .map(|nodes| BTreeSet::clone(&nodes))
            .unwrap_or_default()
    }

    /// Applies `event` to the obligation of `node` at `now`.
    pub(crate) fn step(&mut self, node: usize, event: Event, now: Tick) {
        let Some(obligation) = self.get(node) else {
            return;
        };
        let (record, effects) = obligation.record.step(event, now);
        match event {
            Event::Await { waiter } => self.await_on(waiter, node),
            Event::Release { waiter } => self.forget(waiter, node),
            Event::Invalidate | Event::Elapse => {}
        }
        self.install(node, record, effects);
    }

    /// Applies the end of `attempt` at `now`. A refused completion changes
    /// nothing.
    pub(crate) fn complete<E>(
        &mut self,
        node: NodeId,
        attempt: AttemptId,
        completion: Completion<V>,
        now: Tick,
    ) -> Result<(), Error<E>> {
        let obligation = self.get(node.index()).ok_or(Error::NotAsync { node })?;
        let succeeded = matches!(completion, Completion::Succeeded(_));
        let (record, effects) = obligation.record.complete(attempt, succeeded, now)?;
        // An attempt that ended needs no start, reported or not.
        let id = obligation.id;
        self.outbox.retain(|command| {
            !matches!(command, Command::Start { node, attempt: started, .. }
                if *node == id && *started == attempt)
        });
        if let Completion::Succeeded(result) = completion {
            self.update(node.index(), |obligation| obligation.result = Some(result));
        }
        self.install(node.index(), record, effects);
        Ok(())
    }

    pub(super) fn await_on(&mut self, waiter: usize, node: usize) {
        let mut nodes = self.awaited_by(waiter);
        nodes.insert(node);
        let Ok(put) = self.awaiting.insert(waiter, Arc::new(nodes));
        self.awaiting = put;
    }

    pub(super) fn forget(&mut self, waiter: usize, node: usize) {
        let mut nodes = self.awaited_by(waiter);
        if !nodes.remove(&node) {
            return;
        }
        let edit = match nodes.is_empty() {
            true => Edit::Remove(waiter),
            false => Edit::Put(waiter, Arc::new(nodes)),
        };
        let Ok(edited) = self.awaiting.edit_batch([edit]);
        self.awaiting = edited;
    }

    fn install(&mut self, node: usize, record: Record, effects: Vec<Effect>) {
        debug_assert!(
            record.is_consistent(),
            "a transition left an inconsistent record"
        );
        let Some((id, request)) = self.update(node, |obligation| {
            obligation.record = record;
            (obligation.id, obligation.request.clone())
        }) else {
            return;
        };
        for effect in effects {
            match effect {
                // Every start has waiters, and waiters only while a request exists.
                Effect::Start(attempt) => {
                    if let Some(request) = request.clone() {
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
    pub(in crate::graph) fn assert_waiters(&self, derived: impl Fn(usize) -> bool) {
        let mut pairs = 0;
        for entry in self.entries.iter() {
            let Ok((node, obligation)) = entry;
            let waiters = &obligation.record.waiters;
            assert!(obligation.request.is_some() || waiters.is_empty());
            for waiter in waiters {
                assert!(derived(*waiter), "node {waiter} waits but is not derived");
                assert!(self.awaited_by(*waiter).contains(&node));
                pairs += 1;
            }
        }
        let indexed: usize = self
            .awaiting
            .iter()
            .map(|entry| entry.map_or(0, |(_, nodes)| nodes.len()))
            .sum();
        assert_eq!(pairs, indexed);
    }

    pub(in crate::graph) fn take_commands(&mut self) -> Vec<Command<V>> {
        std::mem::take(&mut self.outbox)
    }
}
