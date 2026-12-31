//! Operator diagnostics for installed transactions and live dispatch.
use crate::Error;
use std::sync::{Arc, Mutex};
pub use worth_home::{LiveDispatch, TransactionEvent, TransactionKind};
use worth_id::EntityId;

use crate::memo::ReadingStats;
/// The home's diagnostic feeds.
pub struct Diagnostics {
    memo: std::sync::Weak<Mutex<crate::memo::MemoStore>>,
    graph: Arc<Mutex<worth_relational::Readings>>,
    readings: Arc<Mutex<ReadingStats>>,
    dispatch: worth_home::DispatchMeter,
    lowered: Arc<worth_query_settle::Lowered>,
    /// The home's own, whose counters no fork or other home shares.
    schema: worth_relational::Schema,
    pub(crate) home: std::sync::Weak<crate::home::Core>,
}

impl<P> crate::Home<P> {
    /// The home's diagnostic feeds, without retaining the directory writer.
    #[inline]
    pub fn diagnostics(&self) -> Diagnostics {
        self.core.diagnostics()
    }
}

impl crate::home::Core {
    fn diagnostics(self: &Arc<Self>) -> Diagnostics {
        Diagnostics {
            memo: Arc::downgrade(&self.memo),
            graph: self.rel.readings(),
            readings: self.readings.clone(),
            dispatch: self.rel.dispatch_meter(),
            home: Arc::downgrade(self),
            lowered: self.lowered.clone(),
            schema: self.rel.schema().clone(),
        }
    }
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

    /// Shared evaluations attempted and stopped in this home, including
    /// speculative work. A completed flight or persisted hit costs no attempt.
    pub fn shared_attempts<Q: worth_query_decl::lowering::WorthShared>(
        &self,
    ) -> Result<(u64, u64), Error> {
        self.lowered.confinement().check()?;
        Ok(self.schema.shared_attempts(Q::FINGERPRINT.namespace()))
    }

    /// Rank cells examined by topological settlement since opening this home.
    pub fn rank_reads(&self) -> u64 {
        self.schema.rank_reads()
    }

    /// Authorized reduction range lookups, including producer evaluations.
    pub fn reduction_reads(&self) -> u64 {
        self.schema.reduction_reads()
    }

    /// Rows entered and visible edges consumed in bounded searches since open.
    pub fn reach_visits(&self) -> (u64, u64) {
        self.schema.reach_visits()
    }

    /// Cumulative dispatch work across all readers of this home.
    pub fn live_dispatch(&self) -> LiveDispatch {
        self.dispatch.snapshot()
    }

    /// Operator-only settlement counters for W or one subject in this open
    /// home. An environment fork counts apart. Counting starts on first
    /// sample. Spatial attribution visits disjoint regions.
    pub fn settlement_stats<W: worth_query_decl::lowering::WorthProducer>(
        &self,
        subject: Option<EntityId>,
    ) -> Result<crate::ProducerStats, Error> {
        self.settled(W::PRODUCER.name(), subject)
    }

    /// Settlement attempts for a path, including preview and replay work.
    pub fn path_settlement<W: worth_query_decl::lowering::WorthPathProducer>(
        &self,
    ) -> Result<crate::ProducerStats, Error> {
        self.settled(W::NAME, None)
    }

    /// Settlement attempts for a pair producer across all child keys.
    pub fn pair_settlement<W: worth_query_decl::lowering::WorthPairProducer>(
        &self,
    ) -> Result<crate::ProducerStats, Error> {
        self.settled(W::NAME, None)
    }

    fn settled(
        &self,
        name: &'static str,
        subject: Option<EntityId>,
    ) -> Result<crate::ProducerStats, Error> {
        self.lowered.confinement().check()?;
        let (_, aspect) = self.lowered.output(name)?;
        let sample = self.schema.settlement_stats(aspect, subject)?;
        Ok(crate::ProducerStats::settled(sample))
    }

    /// Every transaction published from now on, until the feed is dropped.
    pub fn subscribe_transactions(&self) -> Result<TransactionFeed, Error> {
        let core = self
            .home
            .upgrade()
            .ok_or(worth_relational::Error::HomeClosed)?;
        Ok(TransactionFeed(core.rel.subscribe_transactions()?))
    }
}

/// A bounded cursor over installed transactions.
pub struct TransactionFeed(worth_signal::DeliveryCursor<TransactionEvent>);
impl TransactionFeed {
    pub fn poll(&self) -> Result<Result<Vec<TransactionEvent>, u64>, Error> {
        let (items, missed) = self
            .0
            .poll()
            .map_err(|_| worth_relational::Error::Poisoned)?;
        if missed != 0 {
            return Ok(Err(missed));
        }
        Ok(Ok(items
            .into_iter()
            .map(|event| (*event).clone())
            .collect()))
    }
}

impl Diagnostics {
    /// Cumulative operator work since this home was opened, in it and in
    /// its environment forks.
    pub fn path_stats<W: worth_query_decl::lowering::WorthPathProducer>(
        &self,
    ) -> crate::SettledWork {
        self.settled_work(W::NAME)
    }

    /// The same for a join. A pair that stopped meeting runs no callback.
    pub fn pair_stats<W: worth_query_decl::lowering::WorthPairProducer>(
        &self,
    ) -> crate::SettledWork {
        self.settled_work(W::NAME)
    }

    fn settled_work(&self, producer: &str) -> crate::SettledWork {
        self.lowered.settled_work(producer)
    }
}
