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
use crate::blob::segment::SEGMENTS_DIR;
use crate::blob::store::{BlobSettings, BlobsState, LeaseLog, OpenLease};
use crate::blob::{BlobStore, LEASES_DIR};
use crate::media::{sync_full, FusedMedia};
use crate::{Error, Media};

/// Effects of the read-only scan, in durability order. No cleanup or
/// sync is allowed until the caller accepts the entire recovery image.
pub(crate) enum BlobRepair {
    Remove(String),
    Truncate(String, u64),
    /// A lease log kept for resumption.
    Sync(String),
    /// A segment whose scanned tail may sit only in the page cache.
    SyncSegment(String),
    SyncNamespace(&'static str),
}

impl BlobRepair {
    pub(crate) fn apply(self, media: &dyn Media) -> Result<(), Error> {
        match self {
            Self::Remove(name) => media.remove(&name),
            Self::Truncate(name, end) => media.truncate(&name, end),
            Self::Sync(name) | Self::SyncSegment(name) => sync_full(media, &name),
            Self::SyncNamespace(dir) => media.sync_namespace(dir),
        }
    }

    /// Only a segment sync may wait for the epoch reservation: every
    /// append that could build on an unsynced tail reserves first, and
    /// reading it changes nothing. A removal, a cut or a kept lease is a
    /// recovery decision that must be durable before the store opens.
    pub(crate) fn deferrable(&self) -> bool {
        match self {
            Self::SyncSegment(_) => true,
            Self::SyncNamespace(dir) => *dir == SEGMENTS_DIR,
            Self::Remove(_) | Self::Truncate(..) | Self::Sync(_) => false,
        }
    }
}

impl BlobStore {
    /// Read the index and leases as they will stand after repair.
    pub(crate) fn scan(
        media: Arc<FusedMedia>,
        epoch: u32,
        lease_ttl_epochs: u32,
        settings: BlobSettings,
    ) -> Result<(Self, Vec<BlobRepair>), Error> {
        let mut repairs = Vec::new();
        let (index, committed) = load(media.as_ref(), settings.segment_bytes, &mut repairs)?;
        let mut leases = BTreeMap::new();
        // Inspection has no lease recovery work and cannot race an
        // in-flight upload being completed or aborted by the writer.
        let logs = if media.is_snapshot() {
            Vec::new()
        } else {
            media.list(LEASES_DIR)?
        };
        for file in logs {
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
        let blobs = Self::assemble(media.clone(), media.health(), epoch, settings, state);
        if media.is_snapshot() {
            blobs.gate(Some(Arc::new(move |_| media.require_writer())));
        }
        Ok((blobs, repairs))
    }
}
