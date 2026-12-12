//! Durable epoch visibility and first issuance on a standalone store.
use super::{Error, Store};
use worth_id::RecoveryEpoch;

impl Store {
    /// Latest durable epoch. A clean admitted reopen initially retains
    /// the checkpoint's epoch. Only a reservation permits issuance.
    pub fn epoch(&self) -> RecoveryEpoch {
        self.manifest.epoch()
    }

    pub fn epoch_reserved(&self) -> bool {
        self.epoch() == self.writer_epoch
    }

    /// Reserve before preparing any epoch-derived publication.
    pub fn reserve_epoch(&self) -> Result<(), Error> {
        self.manifest.reserve(self.media.as_ref())
    }
}
