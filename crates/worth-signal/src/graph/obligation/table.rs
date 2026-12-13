//! The obligations of one graph's async nodes, keyed by node: each record,
//! the request and result beside it, who waits on it, and the commands the
//! host has not been told yet. Obligations and waits live in persistent
//! trees, so a fork, or a settlement's savepoint, shares them whole and
//! a change copies only the path to the obligation it touches.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_ptree::{Count, Edit, HeapNodeStore, PTree};

use crate::graph::obligation::policy::{AsyncPolicy, AttemptId};
use crate::graph::obligation::record::{Event, Freshness, Phase, Record};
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
    /// Cancellations awaiting handoff. Starts go directly into the report.
    pub(super) cancellations: Vec<(NodeId, AttemptId)>,
    /// Subjects whose reads or reader sets changed.
    pub(super) unconfirmed: BTreeSet<usize>,
}

impl<V: Clone> ObligationTable<V> {
    pub(crate) fn new() -> Self {
        Self {
            entries: PTree::new(HeapNodeStore::new()),
            awaiting: PTree::new(HeapNodeStore::new()),
            cancellations: Vec::new(),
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

    /// Remove the waits and cancel any attempt handed to the driver.
    pub(in crate::graph) fn unregister(&mut self, node: usize) {
        let Some(obligation) = self.get(node) else {
            return;
        };
        for waiter in &obligation.record.waiters {
            self.forget(*waiter, node);
        }
        if let Some(attempt) = obligation.record.running() {
            self.cancellations.push((obligation.id, attempt));
        }
        self.unconfirmed.remove(&node);
        let Ok(removed) = self.entries.edit_batch([Edit::Remove(node)]);
        self.entries = removed;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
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

    /// Completions, active timers and changes to the reader set require
    /// reconciliation even when the request itself is lazy.
    pub(in crate::graph) fn unconfirmed(&self) -> impl Iterator<Item = usize> + '_ {
        self.unconfirmed.iter().copied()
    }

    pub(in crate::graph) fn take_unconfirmed(&mut self) -> BTreeSet<usize> {
        std::mem::take(&mut self.unconfirmed)
    }

    /// The async nodes `waiter` waits on.
    pub(in crate::graph) fn awaited_by(&self, waiter: usize) -> BTreeSet<usize> {
        let Ok(found) = self.awaiting.get(&waiter);
        found
            .map(|nodes| BTreeSet::clone(&nodes))
            .unwrap_or_default()
    }

    /// Applying policy may stop a running attempt. A replacement is only
    /// possible at the later driver handoff, after net demand is known.
    pub(crate) fn step<E>(&mut self, node: usize, event: Event, now: Tick) -> Result<(), Error<E>> {
        if let Some(old) = self.get(node) {
            let next = old.record.step(event, now)?;
            self.install(&old, next);
        }
        Ok(())
    }

    pub(in crate::graph) fn detach(&mut self, node: usize, reader: usize) {
        self.update(node, |o| o.record.detach(reader));
        self.forget(reader, node);
    }

    pub(in crate::graph) fn attach(&mut self, node: usize, reader: usize) {
        self.update(node, |o| o.record.waiters.insert(reader));
        self.await_on(reader, node);
    }

    pub(in crate::graph) fn cancel_unread(&mut self, node: usize) {
        if let Some(old) = self.get(node) {
            let mut next = old.record.clone();
            next.cancel_unread();
            self.install(&old, next);
        }
    }

    /// The sole point that issues an identity and its completion authority.
    pub(in crate::graph) fn dispatch<E>(
        &mut self,
        old: &Obligation<V>,
        try_number: u32,
        now: Tick,
    ) -> Result<Command<V>, Error<E>> {
        let id = old.id;
        let request = old.request.clone().ok_or(Error::NotAsync { node: id })?;
        let mut record = old.record.clone();
        let attempt = record.start(try_number, now)?;
        let token = CompletionToken::issue(id, attempt);
        self.update(id.index(), |o| {
            o.record = record;
            o.issued = Some(token.clone());
        });
        Ok(Command::Start {
            node: id,
            attempt,
            token,
            request,
        })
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
        let record = obligation.record.complete(attempt, succeeded, now)?;
        self.track(node.index());
        self.update(node.index(), |o| {
            o.record = record;
            o.issued = None;
            if let Completion::Succeeded(result) = completion {
                o.result = Some(result);
            }
        });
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

    fn install(&mut self, old: &Obligation<V>, record: Record) {
        let node = old.id.index();
        debug_assert!(record.is_consistent(self.unconfirmed.contains(&node)));
        if let Some(attempt) = old.record.running()
            && record.running().is_none()
        {
            self.cancellations.push((old.id, attempt));
        }
        self.update(node, |o| {
            if record.running().is_none() {
                o.issued = None;
            }
            o.record = record;
        });
    }

    /// Asserts that only nodes `derived` accepts wait, only on obligations
    /// with a request, and that the index of who waits on what agrees.
    pub(in crate::graph) fn assert_waiters(&self, derived: impl Fn(usize) -> bool) {
        let mut pairs = 0;
        for entry in self.entries.iter() {
            let Ok((node, obligation)) = entry;
            let waiters = &obligation.record.waiters;
            assert!(obligation.request.is_some() || waiters.is_empty());
            if !waiters.is_empty() && obligation.record.needs_start() {
                assert!(
                    self.unconfirmed.contains(&node),
                    "untracked demand for {node}"
                );
            }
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

    pub(in crate::graph) fn has_cancellations(&self) -> bool {
        !self.cancellations.is_empty()
    }

    pub(in crate::graph) fn take_cancellations(&mut self) -> Vec<Command<V>> {
        self.cancellations
            .drain(..)
            .map(|(node, attempt)| Command::Cancel { node, attempt })
            .collect()
    }
}
