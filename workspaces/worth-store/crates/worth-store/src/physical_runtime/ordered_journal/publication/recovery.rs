use super::super::OrderedJournal;
use super::{operation::*, outcome::*};
use crate::physical_runtime::anchored_publication::{Recovery, Resume, Stopped, StoppedPoll};
use crate::physical_runtime::PhysicalMutationHandle;

#[must_use]
pub struct OrderedJournalPublicationRecovery(pub(super) Recovery<JournalPublication>);
pub enum OrderedJournalPublicationResume {
    Committed(OrderedJournalCommitted),
    Ready {
        operation: OrderedJournalPublicationOperation,
        recovery: OrderedJournalPublicationRecovery,
    },
    Busy(OrderedJournalPublicationRecovery),
    Stopped {
        operation: OrderedJournalStoppedPublication,
        recovery: OrderedJournalPublicationRecovery,
    },
    Terminal(OrderedJournalPublicationObservation),
}
#[must_use]
pub struct OrderedJournalStoppedPublication(pub(super) Stopped<JournalPublication>);
pub enum OrderedJournalStoppedPoll {
    Pending(OrderedJournalStoppedPublication),
    Settled(OrderedJournalPublicationObservation),
    Failed(OrderedJournalPublicationFailureCustody),
}

impl OrderedJournalPublicationRecovery {
    pub fn observe(&self) -> OrderedJournalPublicationObservation {
        self.0.publication.observe()
    }

    pub fn resume(self) -> OrderedJournalPublicationResume {
        use OrderedJournalPublicationResume as Outcome;
        let observed = self.observe();
        if observed.terminal().is_some() {
            return self
                .0
                .publication
                .readmit_committed()
                .map_or(Outcome::Terminal(observed), Outcome::Committed);
        }
        match self.0.resume(false) {
            Resume::Busy => Outcome::Busy(self),
            Resume::Ready(operation) => Outcome::Ready {
                operation: OrderedJournalPublicationOperation(operation),
                recovery: self,
            },
            Resume::Stopped(stopped) => Outcome::Stopped {
                operation: OrderedJournalStoppedPublication(stopped),
                recovery: self,
            },
        }
    }

    /// Irreversibly fences advancement without lending a second endpoint.
    pub fn stop(self) -> Self {
        self.0.stop();
        self
    }
}

impl OrderedJournalStoppedPublication {
    pub fn observe(&self) -> OrderedJournalPublicationObservation {
        self.0.publication.observe()
    }

    pub fn request_cancellation(&self) {
        if let Some(attempt) = self.0.publication.worker() {
            PhysicalMutationHandle::new(&attempt).request_cancellation();
        }
    }

    pub fn settle(self, journal: &OrderedJournal<'_>) -> OrderedJournalStoppedPoll {
        match self.0.settle(journal) {
            StoppedPoll::Pending(stopped) => OrderedJournalStoppedPoll::Pending(Self(stopped)),
            StoppedPoll::Settled(stopped) => {
                OrderedJournalStoppedPoll::Settled(stopped.publication.observe())
            }
            StoppedPoll::Failed(stopped, cause) => {
                OrderedJournalStoppedPoll::Failed(OrderedJournalPublicationFailureCustody {
                    stopped: Self(stopped),
                    cause,
                })
            }
        }
    }
}
impl std::fmt::Debug for OrderedJournalPublicationRecovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("OrderedJournalPublicationRecovery")
            .field(&self.observe())
            .finish()
    }
}
impl std::fmt::Debug for OrderedJournalStoppedPublication {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("OrderedJournalStoppedPublication")
            .field(&self.observe())
            .finish()
    }
}
