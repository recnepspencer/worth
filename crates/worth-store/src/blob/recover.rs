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

impl BlobStore {
    /// Opens the blob store over `media`, recovering the index and every
    /// lease log and reaping leases older than `lease_ttl_epochs` recovery
    /// epochs.
    pub(crate) fn open(
        media: Arc<dyn Media>,
        health: Health,
        epoch: u32,
        lease_ttl_epochs: u32,
        settings: BlobSettings,
    ) -> Result<Self, Error> {
        let (index, committed) = load(media.as_ref(), settings.segment_bytes)?;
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
                media.remove(&name)?;
                continue;
            };
            if log.valid_len < log.log_len {
                media.truncate(&name, log.valid_len)?;
            } else {
                sync_full(media.as_ref(), &name)?;
            }
            leases.insert(lease, OpenLease::new(log.record, false, LeaseLog::Current));
        }
        if !leases.is_empty() {
            media.sync_namespace(LEASES_DIR)?;
        }
        Ok(Self::assemble(
            media,
            health,
            epoch,
            settings,
            BlobsState::new(leases, index),
        ))
    }
}
