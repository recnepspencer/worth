use std::sync::Arc;

use worth_relational::facade::{history::CommitId, publication::PatchStreamPosition};
use worth_signal::facade::NodeId;

use crate::facade::{
    BridgeMixedCauseOrdering, BridgeMixedCauseOrderingInput, BridgeMixedCauseOrderingLaneKind,
    BridgeMixedCauseOrderingRequest,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryCoalescing {
    /// Retain the latest cause. Superseded deliveries are counted as coalesced.
    KeepLatest,
    /// Retain up to this many deliveries pending acknowledgement.
    BoundedBatch(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackpressurePosture {
    /// Reset the full window and report an overflow marker with the next delivery.
    OverflowMarker,
    /// Keep the newest bounded suffix and report how many older deliveries were lost.
    DropOldest,
    /// Reject incoming deliveries while the window is full. Already committed source
    /// transactions stay committed, and consumers receive the rejected count.
    BlockOrReject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeLiveResumeBasis {
    pub commit: CommitId,
    pub position: PatchStreamPosition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeLiveDeliveryCause {
    Relational(BridgeLiveResumeBasis),
    Signal(Box<[NodeId]>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeLiveDelivery<Event = BridgeLiveDeliveryCause> {
    pub(super) stream: (u64, u64),
    pub(super) sequence: u64,
    pub(super) cause: Event,
    pub(super) basis: Option<BridgeLiveResumeBasis>,
}

impl BridgeLiveDelivery {
    pub(crate) fn stream(&self) -> (u64, u64) {
        self.stream
    }
}

impl<Event> BridgeLiveDelivery<Event> {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn cause(&self) -> &Event {
        &self.cause
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BridgeLiveMissedDeliveries {
    pub coalesced: u64,
    pub overflowed: u64,
    pub dropped_oldest: u64,
    pub rejected: u64,
}

impl BridgeLiveMissedDeliveries {
    pub(super) fn since(self, prior: Self) -> Self {
        Self {
            coalesced: self.coalesced - prior.coalesced,
            overflowed: self.overflowed - prior.overflowed,
            dropped_oldest: self.dropped_oldest - prior.dropped_oldest,
            rejected: self.rejected - prior.rejected,
        }
    }

    pub(super) fn acknowledge(&mut self, observed: Self) {
        self.coalesced = self.coalesced.max(observed.coalesced);
        self.overflowed = self.overflowed.max(observed.overflowed);
        self.dropped_oldest = self.dropped_oldest.max(observed.dropped_oldest);
        self.rejected = self.rejected.max(observed.rejected);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeLiveAcknowledgementDenial {
    Closed,
    ForeignConsumer,
}

#[derive(Debug)]
pub struct BridgeLiveDeliveryBatch<Event = BridgeLiveDeliveryCause> {
    pub(super) consumer: Arc<()>,
    pub(super) through: u64,
    pub(super) entries: Vec<Arc<BridgeLiveDelivery<Event>>>,
    pub(super) missed: BridgeLiveMissedDeliveries,
    pub(super) total_missed: BridgeLiveMissedDeliveries,
    pub(super) resume_basis: Option<BridgeLiveResumeBasis>,
}

impl<Event> BridgeLiveDeliveryBatch<Event> {
    /// The retained deliveries in cursor order. This order is used for acknowledgement.
    pub fn deliveries(&self) -> &[Arc<BridgeLiveDelivery<Event>>] {
        &self.entries
    }

    /// Losses since the consumer acknowledged them. A nonzero overflowed count
    /// is an overflow marker. An eviction is counted if the entry was
    /// unacknowledged when it left the window.
    pub fn missed(&self) -> BridgeLiveMissedDeliveries {
        self.missed
    }

    /// Latest routed patch coordinate observed by this stream, including rejected
    /// deliveries. After a loss, use the canonical source to reconcile from the
    /// last acknowledged basis before acknowledging this batch.
    pub fn resume_basis(&self) -> Option<BridgeLiveResumeBasis> {
        self.resume_basis
    }
}

impl BridgeLiveDeliveryBatch {
    /// Orders this window's causes alongside admitted async or other causes using M17.
    pub fn order_causes(
        &self,
        mut additional: Vec<BridgeMixedCauseOrderingInput>,
    ) -> BridgeMixedCauseOrdering {
        additional.extend(
            self.entries
                .iter()
                .cloned()
                .map(BridgeMixedCauseOrderingInput::Live),
        );
        BridgeMixedCauseOrdering::order(&BridgeMixedCauseOrderingRequest::new(
            BridgeMixedCauseOrderingLaneKind::Authoritative,
            additional,
        ))
    }
}
