//! A wake for one durable program record, which no branch row carries.
use std::sync::Arc;

use worth_query_decl::lowering::{Declares, Record, WorthRecord};
use worth_relational::WatchFootprint;

use super::Changes;
use crate::home::record_of;
use crate::{Error, Home, Session};

/// Keeps a record's wake registered. Drop it to stop listening.
#[must_use = "dropping the watch unsubscribes it"]
pub struct RecordWatch {
    changes: Changes,
}

impl<P> Home<P> {
    /// Wakes `watcher` when durable keyed record `key` of `R` is written or
    /// deleted, or when its own authority on its branch moves. `wake` runs
    /// once until [`RecordWatch::changed`] and should only schedule a read.
    /// An expired record reads as absent from its deadline, and wakes when
    /// the home retires it.
    /// Records are governance's to read, so only a holder of the home may
    /// tell a session when one moves; a session of another home is refused.
    #[inline]
    pub fn watch_record<R: WorthRecord>(
        &self,
        watcher: &Session<P>,
        key: &R::Key,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<RecordWatch, Error>
    where
        P: Declares<Record, R>,
    {
        self.core.watch_record::<R>(&watcher.inner, key, wake)
    }
}

impl crate::home::Core {
    fn watch_record<R: WorthRecord>(
        self: &std::sync::Arc<Self>,
        watcher: &crate::session::SessionCore,
        key: &R::Key,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<RecordWatch, Error> {
        if !Arc::ptr_eq(self, &watcher.core) {
            return Err(Error::unsupported(
                R::ROW_NAME,
                "a record is watched by a session of its own home",
            ));
        }
        let mut changes = watcher.changes()?;
        let encoded = R::encode_record_key(key)?;
        let record = record_of(self, R::ROW_NAME, &encoded)?;
        let footprint = WatchFootprint::new().home_record(record);
        changes.cursor.narrow(footprint)?;
        changes.cursor.rouse(wake)?;
        Ok(RecordWatch { changes })
    }
}

impl RecordWatch {
    /// Whether the record or the watcher's authority may have moved since
    /// the last call, which the next move then wakes again. Ask before
    /// reading the record, so no write falls between. Follows the watcher
    /// onto the branch it stands on now, and refuses once it may no longer
    /// enter that branch. A refused call keeps the move for the next one,
    /// which answers it once.
    pub fn changed(&mut self) -> Result<bool, Error> {
        let wake = self.changes.cursor.poll()?;
        self.changes.cursor.delivered();
        Ok(wake.owed.any())
    }
}
