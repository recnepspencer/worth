//! Opening the blob store: recover the index from the segments (see
//! `index_file`), then every lease log.
//!
//! A lease log whose lease an object frame names committed (the commit
//! crashed before deleting it), whose header is unreadable, or whose lease
//! outlived its time to live is deleted. Any other log's valid prefix is
//! its durable progress, and a torn tail past it is cut off, so a resumed
//! upload appends after whole frames. A process crash can leave a log (or
//! its name) only in the page cache, and the resumed upload's appends
//! never sync the directory again, so every log kept is synced, and the
//! leases directory once, before the store opens.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::blob::index_file::load;
use crate::blob::lease::{lease_name, parse_lease, replay};
use crate::blob::store::{BlobSettings, BlobsState, LeaseLog, OpenLease};
use crate::blob::{BlobStore, LEASES_DIR};
use crate::media::{sync_full, Health};
use crate::{Error, Media};

/// Effects of the read-only scan, in durability order. No cleanup or
/// sync is allowed until the caller accepts the entire recovery image.
pub(crate) enum BlobRepair {
    Remove(String),
    Truncate(String, u64),
    Sync(String),
    SyncNamespace(&'static str),
}

impl BlobRepair {
    pub(crate) fn apply(self, media: &dyn Media) -> Result<(), Error> {
        match self {
            Self::Remove(name) => media.remove(&name),
            Self::Truncate(name, end) => media.truncate(&name, end),
            Self::Sync(name) => sync_full(media, &name),
            Self::SyncNamespace(dir) => media.sync_namespace(dir),
        }
    }
}

impl BlobStore {
    /// Repair an immutable object from independently verified bytes. An
    /// unreadable frame can still have an index entry. Bypass deduplication
    /// for these chunks and roll past any tail awaiting recovery repairs.
    pub(crate) fn restore_object(&self, id: crate::BlobId, donor: &Self) -> Result<(), Error> {
        let bytes = donor.read_bytes(id, false)?;
        if super::sha256(&bytes) != id.to_bytes() {
            return Err(Error::ArchiveDiverged);
        }
        {
            let mut state = self.inner.state()?;
            state.index.detach_tail();
            for chunk in bytes.chunks(super::CHUNK_BYTES) {
                state.index.remove_chunk(&super::sha256(chunk));
            }
        }
        if self.put(&bytes)? != id {
            return Err(Error::ArchiveDiverged);
        }
        self.verify_object(id)
    }

    /// Read the index and leases as they will stand after repair.
    pub(crate) fn scan(
        media: Arc<dyn Media>,
        health: Health,
        epoch: u32,
        lease_ttl_epochs: u32,
        settings: BlobSettings,
        clustered: bool,
    ) -> Result<(Self, Vec<BlobRepair>), Error> {
        let mut repairs = Vec::new();
        let (index, committed) = load(media.as_ref(), settings.segment_bytes, &mut repairs)?;
        let mut leases = BTreeMap::new();
        for file in media.list(LEASES_DIR)? {
            let Some(lease) = parse_lease(&file) else {
                continue;
            };
            let name = lease_name(lease);
            let log = replay(media.as_ref(), &name)?.filter(|log| log.record.lease == lease);
            let Some(log) = log.filter(|log| {
                let expires = log.record.created_epoch.saturating_add(lease_ttl_epochs);
                expires >= epoch && !committed.contains(&lease)
            }) else {
                repairs.push(BlobRepair::Remove(name));
                continue;
            };
            if log.valid_len < log.log_len {
                repairs.push(BlobRepair::Truncate(name, log.valid_len));
            } else {
                repairs.push(BlobRepair::Sync(name));
            }
            leases.insert(lease, OpenLease::new(log.record, false, LeaseLog::Current));
        }
        if !leases.is_empty() {
            repairs.push(BlobRepair::SyncNamespace(LEASES_DIR));
        }
        // Import-only restart reuses the source epoch. Do not reuse an
        // outstanding local lease number when no writer epoch was issued.
        let floor = leases
            .keys()
            .chain(&committed)
            .map(|id| id.get())
            .filter(|id| id >> 32 == u64::from(epoch))
            .map(|id| id & u64::from(u32::MAX))
            .max()
            .unwrap_or_default();
        let mut state = BlobsState::new(leases, index);
        state.next_lease = floor;
        let blobs = Self::assemble(media, health, epoch, settings, state, clustered);
        Ok((blobs, repairs))
    }
}
