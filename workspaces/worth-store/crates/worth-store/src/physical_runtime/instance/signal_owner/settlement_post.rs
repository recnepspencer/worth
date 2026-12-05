//! Settlement notifications posted without awaiting the Signal worker.
//!
//! A settlement only reports a physical effect that already happened; nothing
//! on the commit path consumes its outcome before the next Signal admission.
//! The poster enqueues the completion envelope on the settlement lane and
//! continues. The worker applies the whole lane as one completion batch after
//! dequeuing any command and before applying it, so every command enqueued
//! after a post observes that settlement already applied. Outcomes are
//! harvested, in posting order, by the next derived-state reconciliation.

use std::sync::mpsc;

use worth_signal::facade::RawCompletionEnvelope;

use super::{
    graph::PhysicalSignalGraph, lifecycle_join::settlement_envelope,
    mailbox::PhysicalSignalMailbox, PhysicalWorkSignalOwner,
};
use crate::physical_runtime::{
    PhysicalSignalSettlementOutcome, PhysicalWorkIdentity, SettledPhysicalWork,
};

pub(super) struct PostedPhysicalSettlement {
    envelope: RawCompletionEnvelope,
    reply: mpsc::SyncSender<PhysicalSignalSettlementOutcome>,
}

pub(super) type PhysicalSignalSettlementLane = PhysicalSignalMailbox<PostedPhysicalSettlement>;

impl PhysicalWorkSignalOwner {
    /// Settles `settled` without a worker round trip. Returns the outcome when
    /// it is decided without the worker; otherwise the outcome arrives through
    /// [`Self::harvest_posted_settlements`].
    pub(in crate::physical_runtime) fn post_settlement(
        &self,
        settled: &SettledPhysicalWork,
    ) -> Option<PhysicalSignalSettlementOutcome> {
        if let Some(outcome) = self.settle_without_derived_completion(settled) {
            return Some(outcome);
        }
        let identity = settled.intent().identity();
        let route = settled.signal_binding();
        let envelope = settlement_envelope(settled);
        let posted = self
            .require_available()
            .ok()
            .and_then(|()| self.route(route))
            .and_then(|_| self.graph_worker.post_settlement(envelope.clone()));
        let Some(outcome) = posted else {
            if !self.reconciliation.retain(identity, route, envelope) {
                self.admission_status.revoke();
            }
            return Some(PhysicalSignalSettlementOutcome::DerivedStateUnavailable);
        };
        self.reconciliation
            .track_posted(identity, route, envelope, outcome);
        None
    }

    /// Outcomes of every posted settlement, in posting order. A settlement the
    /// worker could not apply becomes an ordinary reconciliation obligation.
    pub(in crate::physical_runtime) fn harvest_posted_settlements(
        &self,
    ) -> Vec<(PhysicalWorkIdentity, PhysicalSignalSettlementOutcome)> {
        self.reconciliation
            .harvest_posted(|| self.admission_status.revoke())
    }
}

impl PostedPhysicalSettlement {
    pub(super) const fn new(
        envelope: RawCompletionEnvelope,
        reply: mpsc::SyncSender<PhysicalSignalSettlementOutcome>,
    ) -> Self {
        Self { envelope, reply }
    }
}

/// Worker side: applies every queued notification as one completion batch.
/// Returns whether any notification was applied.
pub(super) fn apply_posted_settlements(
    graph: &mut PhysicalSignalGraph,
    lane: &PhysicalSignalSettlementLane,
) -> bool {
    let mut envelopes = Vec::new();
    let mut replies = Vec::new();
    while let Some(posted) = lane.pop() {
        envelopes.push(posted.envelope);
        replies.push(posted.reply);
    }
    if envelopes.is_empty() {
        return false;
    }
    let outcomes = graph.record_settlement_batch(envelopes);
    for (reply, outcome) in replies.into_iter().zip(outcomes.iter()) {
        let _ = reply.send(*outcome);
    }
    true
}
