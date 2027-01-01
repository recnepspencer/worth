//! Operator diagnostics for installed transactions, settlement counters and live dispatch.

use std::sync::{Arc, Mutex, Weak};

use worth_home::{LiveDispatch, TransactionEvent};
use worth_id::EntityId;
use worth_query_decl::lowering::{
    Declares, Producer, QuestionSpec, WorthPairProducer, WorthPathProducer, WorthProducer,
    WorthShared,
};
use worth_query_host::{Error, ReadHead};
use worth_query_runtime::{Core, MemoStore, ProducerStats, ReadingStats, RuntimeSnapshot};
use worth_query_settle::{Lowered, SettledWork};

/// The home's diagnostic feeds.
pub struct Diagnostics {
    memo: Weak<Mutex<MemoStore>>,
    graph: Arc<Mutex<worth_relational::Readings>>,
    readings: Arc<Mutex<ReadingStats>>,
    dispatch: worth_home::DispatchMeter,
    lowered: Arc<Lowered>,
    schema: worth_relational::Schema,
    home: Weak<Core>,
}

impl Diagnostics {
    pub(crate) fn from_core(core: &Arc<Core>) -> Self {
        Self {
            memo: Arc::downgrade(&core.memo),
            graph: core.rel.readings(),
            readings: core.readings.clone(),
            dispatch: core.rel.dispatch_meter(),
            home: Arc::downgrade(core),
            lowered: core.lowered.clone(),
            schema: core.rel.schema().clone(),
        }
    }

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
    pub fn shared_attempts<Q: WorthShared>(&self) -> Result<(u64, u64), Error> {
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

    /// Operator-only settlement counters for `W` or one subject in this open
    /// home. An environment fork counts apart. Counting starts on first
    /// sample. Spatial attribution visits disjoint regions.
    pub fn settlement_stats<W: WorthProducer>(
        &self,
        subject: Option<EntityId>,
    ) -> Result<ProducerStats, Error> {
        self.settled(W::PRODUCER.name(), subject)
    }

    /// Operator-only demand/memo counters for recipe `W` on `pin`.
    pub fn question_stats<W: QuestionSpec>(
        &self,
        pin: &ReadHead<impl Declares<Producer, W>>,
        question: Option<&W::Question>,
    ) -> Result<ProducerStats, Error> {
        let core = self
            .home
            .upgrade()
            .ok_or(worth_relational::Error::HomeClosed)?;
        pin.runtime_question_stats::<W>(&core, question)
    }

    /// Settlement attempts for a path, including preview and replay work.
    pub fn path_settlement<W: worth_query_decl::lowering::WorthPathProducer>(
        &self,
    ) -> Result<ProducerStats, Error> {
        self.settled(W::NAME, None)
    }

    /// Settlement attempts for a pair producer across all child keys.
    pub fn pair_settlement<W: worth_query_decl::lowering::WorthPairProducer>(
        &self,
    ) -> Result<ProducerStats, Error> {
        self.settled(W::NAME, None)
    }

    fn settled(
        &self,
        name: &'static str,
        subject: Option<EntityId>,
    ) -> Result<ProducerStats, Error> {
        self.lowered.confinement().check()?;
        let (_, aspect) = self.lowered.output(name)?;
        let sample = self.schema.settlement_stats(aspect, subject)?;
        Ok(ProducerStats::settled(sample))
    }

    /// Every transaction published from now on, until the feed is dropped.
    /// Subscribe before the edit, then match the event to the publication receipt
    /// by commit ID. The event's optional `work` includes hidden rows and producers.
    /// Keep it with the operator, outside every session and disclosed response.
    pub fn subscribe_transactions(&self) -> Result<TransactionFeed, Error> {
        let core = self
            .home
            .upgrade()
            .ok_or(worth_relational::Error::HomeClosed)?;
        Ok(TransactionFeed(core.rel.subscribe_transactions()?))
    }

    /// Cumulative operator work since this home was opened, in it and in
    /// its environment forks.
    pub fn path_stats<W: WorthPathProducer>(&self) -> SettledWork {
        self.lowered.settled_work(W::NAME)
    }

    /// The same for a join. A pair that stopped meeting runs no callback.
    pub fn pair_stats<W: WorthPairProducer>(&self) -> SettledWork {
        self.lowered.settled_work(W::NAME)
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
