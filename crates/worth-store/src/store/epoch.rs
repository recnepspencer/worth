//! The epoch this open issues, and its deferred reservation.

use worth_id::RecoveryEpoch;

use super::Store;
use crate::Error;

impl Store {
    /// The recovery epoch this open issues stamps, lease numbers and cuts
    /// under. A clean recovery opened through [`Store::open_admitted`]
    /// publishes it only on the first write (see [`Store::reserve_epoch`]).
    pub fn epoch(&self) -> RecoveryEpoch {
        self.epoch
    }

    /// Whether [`Store::epoch`] is durably reserved.
    pub fn epoch_reserved(&self) -> bool {
        self.manifest.reserved()
    }

    /// Durably reserve [`Store::epoch`] if recovery deferred it: sync the
    /// retained WAL tip and the blob tails recovery left unsynced, then
    /// publish the epoch and recovery cut in the manifest. Every write path
    /// of the store calls it first; afterwards it returns immediately.
    pub fn reserve_epoch(&self) -> Result<(), Error> {
        if self.is_snapshot() {
            return Err(Error::InvalidConfig {
                reason: "read-only snapshot",
            });
        }
        self.manifest.reserve(self.media.as_ref())
    }
}
