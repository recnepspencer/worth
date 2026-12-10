//! Diagnostics: a bounded feed of the transactions the front door
//! published, for inspection panels and tests, delivered through the same
//! release-fenced window live queries use.

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

use worth_id::{BranchId, CommitId, EntityId};
use worth_signal::{Delivery, DeliveryWindow, SubscriberId};

use crate::Error;

/// What kind of movement a transaction was.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransactionKind {
    Batch,
    Undo,
    Redo,
    Checkout,
    Merge,
    CherryPick,
    Revert,
    GestureAdopt,
    ProgramTransition,
}

/// One published transaction.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransactionEvent {
    pub kind: TransactionKind,
    pub branch: BranchId,
    pub commit: Option<CommitId>,
    pub actor: Option<EntityId>,
    /// The WAL position; `0` when nothing was written.
    pub lsn: u64,
}

/// How many transaction events the window keeps.
const WINDOW: NonZeroUsize = NonZeroUsize::MIN.saturating_add(1023);

/// The home's bounded transaction window.
pub(crate) struct TransactionLog {
    window: DeliveryWindow<TransactionEvent>,
}

impl TransactionLog {
    pub(crate) fn new() -> Self {
        Self {
            window: DeliveryWindow::new(WINDOW),
        }
    }

    pub(crate) fn publish(&mut self, event: TransactionEvent) {
        self.window.publish(event).notify();
    }
}

impl crate::home::Core {
    /// Announces a published movement of `branch` by `actor` on the
    /// transaction feed.
    pub(crate) fn announce(
        &self,
        (kind, actor): (TransactionKind, EntityId),
        branch: BranchId,
        receipt: &worth_relational::Receipt,
    ) -> Result<(), Error> {
        let event = TransactionEvent {
            kind,
            branch,
            commit: receipt.commit(),
            actor: Some(actor),
            lsn: receipt.lsn(),
        };
        self.transactions.lock()?.publish(event);
        Ok(())
    }
}

/// The home's diagnostic feeds.
pub struct Diagnostics {
    log: Arc<Mutex<TransactionLog>>,
}

impl Diagnostics {
    pub(crate) fn new(log: Arc<Mutex<TransactionLog>>) -> Self {
        Self { log }
    }

    /// Every transaction published from now on, until the feed is dropped.
    pub fn subscribe_transactions(&self) -> Result<TransactionFeed, Error> {
        let subscriber = self.log.lock()?.window.subscribe();
        Ok(TransactionFeed {
            log: self.log.clone(),
            subscriber,
        })
    }
}

/// One subscriber's view of the transaction window.
pub struct TransactionFeed {
    log: Arc<Mutex<TransactionLog>>,
    subscriber: SubscriberId,
}

impl TransactionFeed {
    /// The transactions since the last poll, or how many were missed when
    /// the window evicted them first.
    pub fn poll(&self) -> Result<Result<Vec<TransactionEvent>, u64>, Error> {
        let delivered = self
            .log
            .lock()?
            .window
            .poll(self.subscriber)
            .map_err(|_| worth_relational::Error::Poisoned)?;
        Ok(match delivered {
            Delivery::Items(items) => Ok(items.iter().map(|event| (**event).clone()).collect()),
            Delivery::Lagged { missed } => Err(missed),
        })
    }
}

impl Drop for TransactionFeed {
    fn drop(&mut self) {
        if let Ok(mut log) = self.log.lock() {
            match log.window.unsubscribe(self.subscriber) {
                // A drop cannot report; a subscriber the window no longer
                // knows has nothing left to release.
                Ok(()) | Err(_) => {}
            }
        }
    }
}
