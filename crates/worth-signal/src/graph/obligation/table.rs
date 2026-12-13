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

use super::command::{Command, Completion, CompletionToken};

/// Which [Serving](crate::Serving) an async node is in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum View {
    Loading,
    Ready,
    Stale(Tick),
    Failed,
}

impl View {
    /// The displayed result keeps its own expiry until settlement replaces it.
    pub(in crate::graph) fn effective(self, now: Tick) -> Self {
        if matches!(self, Self::Stale(until) if now >= until) {
            Self::Loading
        } else {
            self
        }
    }
}

#[derive(Clone)]
pub(crate) struct Obligation<V> {
    pub(crate) id: NodeId,
    pub(in crate::graph) issued: Option<CompletionToken>,
    pub(crate) record: Record,
    pub(crate) request: Option<V>,
    pub(crate) result: Option<V>,
    /// What readers were last served.
    pub(crate) view: View,
    pub(crate) gate_wake: Option<Tick>,
    pub(crate) pending_refresh: bool,
    /// Restored work must be checked against the local request and gate.
    pub(crate) needs_validation: bool,
}

impl<V> Obligation<V> {
    /// What may be served at `now`: a failure is the current request's,
    /// since a changed request leaves `Failed`.
    pub(in crate::graph) fn view_at(&self, now: Tick) -> View {
        match self.record.freshness(now) {
            Freshness::Fresh => View::Ready,
            Freshness::Stale(until) => View::Stale(until),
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
    /// Subjects whose reads or reader sets changed.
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
            issued: None,
            record: Record::new(policy),
            request: None,
            result: None,
            view: View::Loading,
            gate_wake: None,
            pending_refresh: false,
            needs_validation: false,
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
        let cancel = match obligation.record.phase {
            Phase::Running { attempt, .. } if self.queued_start(id, attempt).is_none() => {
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

    /// Queue a subject for net demand reconciliation.
    pub(in crate::graph) fn track(&mut self, subject: usize) {
        self.unconfirmed.insert(subject);
    }

    /// Take just the subjects affected by this settlement.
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

    fn queued_start(&self, id: NodeId, attempt: AttemptId) -> Option<usize> {
        self.outbox.iter().position(|command| {
            matches!(command, Command::Start { node, attempt: started, .. }
                if *node == id && *started == attempt)
        })
    }

    /// Applies `event` to the obligation of `node` at `now`.
    pub(crate) fn step<E>(&mut self, node: usize, event: Event, now: Tick) -> Result<(), Error<E>> {
        let Some(obligation) = self.get(node) else {
            return Ok(());
        };
        // A completion may have queued a rerun before this revision's
        // input edits were evaluated. Only handed-off work is in flight.
        let unsent = match event {
            Event::Invalidate | Event::Defer => obligation
                .record
                .running()
                .filter(|&attempt| self.queued_start(obligation.id, attempt).is_some()),
            Event::Await { .. } | Event::Elapse => None,
        };
        let (record, effects) = obligation.record.step(event, now, unsent)?;
        match event {
            Event::Await { waiter } => self.await_on(waiter, node),
            Event::Invalidate | Event::Defer | Event::Elapse => {}
        }
        self.install(node, record, effects);
        Ok(())
    }

    pub(in crate::graph) fn detach(&mut self, node: usize, reader: usize) {
        self.update(node, |o| o.record.waiters.remove(&reader));
        self.forget(reader, node);
    }

    pub(in crate::graph) fn cancel_unread(&mut self, node: usize) {
        let Some(old) = self.get(node) else {
            return;
        };
        if !old.record.waiters.is_empty() {
            return;
        }
        let mut record = old.record.clone();
        let mut effects = Vec::new();
        record.cancel_unread(&mut effects);
        self.install(node, record, effects);
    }

    /// Starts already queued or owed if a reader joins at settlement.
    pub(in crate::graph) fn pending_starts(&self) -> impl Iterator<Item = usize> + '_ {
        self.queued_starts()
            .chain(self.unconfirmed.iter().copied().filter(|&node| {
                self.get(node)
                    .is_some_and(|o| o.request.is_some() && o.record.needs_start())
            }))
    }

    fn queued_starts(&self) -> impl Iterator<Item = usize> + '_ {
        self.outbox.iter().filter_map(|command| match command {
            Command::Start { node, .. } => Some(node.index()),
            Command::Cancel { .. } => None,
        })
    }

    pub(in crate::graph) fn starts(&self) -> u64 {
        self.queued_starts().map(|_| 1u64).sum()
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
        // Admission checked the token and timeout transition. Let the same
        // elapse step consume a coincident poll in either callback order.
        if obligation.record.expired(now) {
            return Ok(());
        }
        let succeeded = matches!(completion, Completion::Succeeded(_));
        let (record, effects) = obligation.record.complete(attempt, succeeded, now)?;
        // An attempt that ended needs no start, reported or not.
        if let Some(at) = self.queued_start(obligation.id, attempt) {
            self.outbox.remove(at);
        }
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
            record.is_consistent(self.unconfirmed.contains(&node)),
            "a transition left an inconsistent record"
        );
        let Some((id, request)) = self.update(node, |obligation| {
            if !matches!(record.phase, Phase::Running { .. }) {
                obligation.issued = None;
            }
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
                        let token = CompletionToken::issue(id, attempt);
                        self.update(node, |o| o.issued = Some(token.clone()));
                        self.outbox.push(Command::Start {
                            token,
                            node: id,
                            attempt,
                            request,
                        });
                    }
                }
                // An attempt the host was never told to start needs no cancel.
                Effect::Abort(attempt) => match self.queued_start(id, attempt) {
                    Some(at) => {
                        self.outbox.remove(at);
                    }
                    None => self.outbox.push(Command::Cancel { node: id, attempt }),
                },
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
