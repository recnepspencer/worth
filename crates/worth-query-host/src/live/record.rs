//! A wake for one durable program record, which no branch row carries.
use worth_home::Subscription;
use worth_query_decl::{Declares, Record, WorthRecord};
use worth_relational::WatchFootprint;
use worth_value::Value;

use crate::home::record_of;
use crate::lifecycle::FrontDoorOp;
use crate::{Error, Home, Session};

/// Keeps a record's wake registered. Drop it to stop listening.
#[must_use = "dropping the watch unsubscribes it"]
pub struct RecordWatch(Subscription);

impl<P> Home<P> {
    /// Wakes `watcher` when durable keyed record `key` of `R` is written or
    /// deleted, or when its own authority on its branch moves. `wake` runs
    /// once until [`RecordWatch::changed`] and should only schedule a read.
    /// Records are governance's to read, so only a holder of the home may
    /// tell a session when one moves.
    pub fn watch_record<R: WorthRecord>(
        &self,
        watcher: &Session<P>,
        key: &[Value],
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<RecordWatch, Error>
    where
        P: Declares<Record, R>,
    {
        let core = &self.core;
        core.admit(FrontDoorOp::Live)?;
        let (branch, reader) = (watcher.branch()?, watcher.reader());
        core.open_view(branch, reader, None)?;
        let record = record_of(core, R::ROW_NAME, key)?;
        let subscription = core.rel.subscribe(branch, reader)?;
        subscription.narrow(WatchFootprint::new().home_record(record))?;
        subscription.on_dirty(wake)?;
        Ok(RecordWatch(subscription))
    }
}

impl RecordWatch {
    /// Whether the record or the watcher's authority may have moved since
    /// the last call, which the next move then wakes again. Ask before
    /// reading the record, so no write falls between.
    pub fn changed(&self) -> Result<bool, Error> {
        let polled = self.0.poll()?;
        Ok(polled.lagged > 0 || !polled.changes.is_empty())
    }
}
