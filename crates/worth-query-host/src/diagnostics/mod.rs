//! Diagnostics: a bounded feed of the transactions the front door
//! published, for inspection panels and tests, delivered through the same
//! release-fenced window live queries use.

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::CommitKind;
use worth_signal::{Delivery, DeliveryWindow, SubscriberId};

use crate::Error;
pub use worth_home::LiveDispatch;

/// What kind of movement a transaction was.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransactionKind {
    Action,
    Undo,
    Redo,
    Checkout,
    Merge,
    CherryPick,
    Revert,
    GestureAdopt,
    ProgramTransition,
}

/// The front-door movement a commit of `kind` records: a commit is a
/// batch unless the spine made it as a merge, replay, adoption or
/// transition. Undo, redo and checkout move a branch without a commit.
impl From<CommitKind> for TransactionKind {
    fn from(kind: CommitKind) -> Self {
        match kind {
            CommitKind::Merge => TransactionKind::Merge,
            CommitKind::CherryPick => TransactionKind::CherryPick,
            CommitKind::Revert => TransactionKind::Revert,
            CommitKind::GestureAdopt => TransactionKind::GestureAdopt,
            CommitKind::ProgramTransition => TransactionKind::ProgramTransition,
            CommitKind::Root | CommitKind::User | CommitKind::Reconcile => TransactionKind::Action,
        }
    }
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

use crate::memo::ReadingStats;
/// The home's diagnostic feeds.
pub struct Diagnostics {
    memo: std::sync::Weak<Mutex<crate::memo::MemoStore>>,
    graph: Arc<Mutex<worth_relational::Readings>>,
    readings: Arc<Mutex<ReadingStats>>,
    dispatch: worth_home::DispatchMeter,
    lowered: Arc<crate::schema::Lowered>,
    log: Arc<Mutex<TransactionLog>>,
}

impl Diagnostics {
    /// Raw reading work since opening this home.
    pub fn reading_stats(&self) -> ReadingStats {
        let memo = self.memo.upgrade();
        let mut store = memo
            .as_ref()
            .map(|m| m.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        if let Some(store) = store.as_mut() {
            store.stats();
        }
        let mut stats = *self
            .readings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (stats.marked, stats.nodes) = self
            .graph
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .counts();
        stats
    }

    pub(crate) fn new(
        memo: std::sync::Weak<Mutex<crate::memo::MemoStore>>,
        readings: Arc<Mutex<ReadingStats>>,
        graph: Arc<Mutex<worth_relational::Readings>>,
        dispatch: worth_home::DispatchMeter,
        log: Arc<Mutex<TransactionLog>>,
        lowered: Arc<crate::schema::Lowered>,
    ) -> Self {
        Self {
            memo,
            readings,
            graph,
            dispatch,
            log,
            lowered,
        }
    }

    /// Cumulative dispatch work across all readers of this home.
    pub fn live_dispatch(&self) -> LiveDispatch {
        self.dispatch.snapshot()
    }

    /// Operator-only settlement counters for W or one subject across the
    /// installed schema, including its environment forks. Counting starts
    /// on first sample. Spatial attribution visits disjoint regions.
    pub fn settlement_stats<W: worth_query_decl::WorthProducer>(
        &self,
        subject: Option<EntityId>,
    ) -> Result<crate::ProducerStats, Error> {
        let (_, aspect) = self.lowered.produced(W::PRODUCER.name())?;
        let worth_relational::SettlementStats {
            executions,
            early_cutoffs,
            footprint_skips,
            probe_candidates,
            probe_hits,
        } = self.lowered.schema.settlement_stats(aspect, subject)?;
        Ok(crate::ProducerStats {
            executions,
            early_cutoffs,
            footprint_skips,
            probe_candidates,
            probe_hits,
            ..Default::default()
        })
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

impl Diagnostics {
    /// Cumulative operator work since this home was opened.
    pub fn path_stats<W: worth_query_decl::WorthPathProducer>(&self) -> crate::PathStats {
        self.settled_work(W::NAME)
    }

    /// The same for a join. A pair that stopped meeting runs no callback.
    pub fn pair_stats<W: worth_query_decl::WorthPairProducer>(&self) -> crate::PairStats {
        self.settled_work(W::NAME)
    }

    fn settled_work(&self, producer: &str) -> crate::PathStats {
        let meter = self.lowered.meters.get(producer);
        meter.map(|meter| meter.read()).unwrap_or_default()
    }
}
