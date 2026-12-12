//! The `WRSTMAN3` manifest: the one durable root of a store.
//!
//! The manifest is only ever published by `atomic_replace`, so after any
//! crash it is either the previous version or the next one. It records the
//! reserved epoch, recovery cut, durable floor, the last checkpoint (its
//! LSN, generation, page index and roots), and the first WAL segment that
//! checkpoint still needs.

mod voter;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
pub(crate) use voter::VoterState;
pub use voter::{ClusterConfig, ClusterGenesis, ClusterId, LogCoord, MemberKey, StoreRole};

use worth_id::{HomeId, RecoveryEpoch, Stamp};

use crate::little_endian::{LeReader, LeWriter};
use crate::media::{sync_full, Health};
use crate::wal::{Segment, WalLog, WAL_DIR};
use crate::{Error, Media, PageRef};

pub(crate) const MANIFEST_NAME: &str = "manifest";
const MAGIC: &[u8; 8] = b"WRSTMAN3";

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Manifest {
    pub(crate) voter: Option<Box<VoterState>>,
    pub(crate) home: HomeId,
    /// The recovery epoch reserved by the last open; commits carry it.
    pub(crate) epoch: u32,
    /// The last valid LSN found by the recovery that reserved `epoch`.
    pub(crate) recovery_cut: u64,
    /// Contiguous synced prefix protected by this publication, including
    /// every durable receipt. A checkpoint may trail this end.
    pub(crate) durable_through: u64,
    pub(crate) checkpoint_lsn: u64,
    pub(crate) checkpoint_generation: u64,
    pub(crate) wal_first_segment: u64,
    /// The generation of the page index file; zero when no page was checkpointed.
    pub(crate) page_index: u64,
    pub(crate) replica: Option<crate::enrollment::replica::ReplicaEnrollment>,
    pub(crate) archive: Option<crate::enrollment::Enrollment>,
    pub(crate) roots: Vec<PageRef>,
}

impl Manifest {
    pub(crate) fn fresh(home: HomeId) -> Self {
        Self {
            home,
            voter: None,
            epoch: 0,
            recovery_cut: 0,
            durable_through: 0,
            checkpoint_lsn: 0,
            checkpoint_generation: 0,
            wal_first_segment: 1,
            page_index: 0,
            archive: None,
            replica: None,
            roots: Vec::new(),
        }
    }

    /// A fresh manifest whose log resumes strictly above `floor`: its
    /// checkpoint covers the floor's LSN and its next recovery reserves an
    /// epoch past the floor's, so no `(epoch, LSN)` stamp, nor any id
    /// derived from an LSN, repeats one issued at or below the floor.
    pub(crate) fn above(home: HomeId, floor: Stamp) -> Self {
        let lsn = floor.seq().get();
        Self {
            epoch: floor.epoch().get(),
            recovery_cut: lsn,
            durable_through: lsn,
            checkpoint_lsn: lsn,
            ..Self::fresh(home)
        }
    }

    pub(crate) fn role(&self) -> StoreRole {
        if self.voter.is_some() {
            StoreRole::ClusterVoter
        } else {
            StoreRole::Standalone
        }
    }
    pub(crate) fn encode(&self) -> Result<Vec<u8>, Error> {
        self.encode_through(self.durable_through)
    }

    fn encode_through(&self, through: u64) -> Result<Vec<u8>, Error> {
        let mut writer = LeWriter::with_capacity(85 + 16 * self.roots.len());
        writer
            .bytes(MAGIC)
            .bytes(&self.home.to_bytes())
            .u32(self.epoch)
            .u64(self.recovery_cut)
            .u64(through)
            .u64(self.checkpoint_lsn)
            .u64(self.checkpoint_generation)
            .u64(self.wal_first_segment)
            .u64(self.page_index)
            .count(self.roots.len())?;
        for root in &self.roots {
            writer.bytes(&root.to_bytes());
        }
        match self.voter.as_deref() {
            None => {
                writer.u8(0);
            }
            Some(voter) => {
                writer.u8(1);
                voter.write(&mut writer);
            }
        }
        if let Some(value) = self.replica {
            value.encode(&mut writer);
        } else if let Some(value) = self.archive {
            value.encode(&mut writer);
        }
        Ok(writer.finish_with_crc())
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut reader = LeReader::checked(MANIFEST_NAME, bytes)?;
        reader.expect(MAGIC, "unsupported manifest format")?;
        let home = HomeId::from_bytes(reader.array()?);
        let epoch = reader.u32()?;
        let recovery_cut = reader.u64()?;
        let durable_through = reader.u64()?;
        let checkpoint_lsn = reader.u64()?;
        let checkpoint_generation = reader.u64()?;
        let wal_first_segment = reader.u64()?;
        let page_index = reader.u64()?;
        let count = reader.count(16)?;
        let mut roots = Vec::with_capacity(count);
        for _ in 0..count {
            roots.push(PageRef::from_bytes(reader.array()?));
        }
        let voter = match reader.u8()? {
            0 => None,
            1 => {
                let state = VoterState::read(&mut reader, home)?;
                if u64::from(epoch) != state.term
                    || checkpoint_lsn != state.snapshot_boundary.lsn
                    || durable_through < state.committed.lsn
                    || durable_through == u64::MAX
                    || state.pending_trim.is_some_and(|p| p.lsn != durable_through)
                    || wal_first_segment == 0
                    || recovery_cut != 0
                    || checkpoint_generation != 0
                    || !roots.is_empty()
                    || page_index != 0
                    || !reader.rest().is_empty()
                {
                    return Err(Error::corrupt(
                        MANIFEST_NAME,
                        0,
                        "inconsistent voter manifest",
                    ));
                }
                Some(Box::new(state))
            }
            _ => return Err(Error::corrupt(MANIFEST_NAME, 0, "unknown store role")),
        };
        let (replica, archive) = if matches!(reader.rest().first(), Some(5..=8)) {
            (
                Some(crate::enrollment::replica::ReplicaEnrollment::decode(
                    &mut reader,
                    checkpoint_lsn,
                    durable_through,
                    epoch,
                )?),
                None,
            )
        } else {
            (
                None,
                crate::enrollment::Enrollment::decode(
                    &mut reader,
                    checkpoint_lsn,
                    durable_through,
                )?,
            )
        };
        reader.end()?;
        Ok(Self {
            voter,
            home,
            epoch,
            recovery_cut,
            durable_through,
            checkpoint_lsn,
            checkpoint_generation,
            wal_first_segment,
            page_index,
            replica,
            archive,
            roots,
        })
    }
}

// Even copies of a home at the same epoch have distinct pending receipts.
static NEXT_OPEN: AtomicU64 = AtomicU64::new(1);

/// Only the admitted standalone writer can reserve. Publish a copy so a
/// failed replace never changes the in-memory epoch.
pub(crate) fn reserve(
    media: &dyn Media,
    previous: &Manifest,
    segment: Option<Segment>,
    last: u64,
    epoch: RecoveryEpoch,
) -> Result<Manifest, Error> {
    if let Some(segment) = segment {
        sync_full(media, &segment.name())?;
        media.sync_namespace(WAL_DIR)?;
    }
    let manifest = Manifest {
        epoch: epoch.get(),
        recovery_cut: last,
        durable_through: last,
        ..previous.clone()
    };
    media.atomic_replace(MANIFEST_NAME, &manifest.encode()?)?;
    Ok(manifest)
}

/// Serializes receipt publication with checkpoints of this open.
pub(crate) struct OpenManifest {
    open: u64,
    current: Mutex<Manifest>,
    durable_epoch: AtomicU32,
    // Empty WAL and, if present, the directory of fully indexed blob segments.
    deferred: Option<(Segment, RecoveryEpoch, Option<&'static str>)>,
    health: Health,
}

/// Only an already published manifest can witness this open's coverage.
pub(crate) struct Coverage {
    open: u64,
    through: u64,
}

impl Coverage {
    pub(crate) fn covers(&self, issuer: u64, lsn: u64) -> bool {
        self.open == issuer && lsn <= self.through
    }
}

impl OpenManifest {
    pub(crate) fn new(
        current: Manifest,
        health: Health,
        deferred: Option<(Segment, RecoveryEpoch, Option<&'static str>)>,
    ) -> Self {
        Self {
            open: NEXT_OPEN.fetch_add(1, Ordering::Relaxed),
            deferred,
            durable_epoch: AtomicU32::new(current.epoch),
            current: Mutex::new(current),
            health,
        }
    }

    pub(crate) fn epoch(&self) -> RecoveryEpoch {
        RecoveryEpoch::new(self.durable_epoch.load(Ordering::Acquire))
    }

    /// WAL stamps and blob lease IDs share this gate, including through
    /// cloned blob handles that outlive the original Store.
    pub(crate) fn reserve(&self, media: &dyn Media) -> Result<(), Error> {
        if let Some((segment, epoch, directory)) = self.deferred
            && self.epoch() != epoch
        {
            let mut current = self.lock()?;
            if current.epoch != epoch.get() {
                if let Some(dir) = directory {
                    media.sync_namespace(dir)?;
                }
                // A checkpoint advancing past the recovery cut sealed
                // this empty successor (header and name) before publishing
                // it. Recreating it would first have advanced the recovery
                // cut to the checkpoint, even if repair then lost power.
                let sealed = current.recovery_cut < current.checkpoint_lsn
                    && current.wal_first_segment == segment.index
                    && current.checkpoint_lsn.checked_add(1) == Some(segment.first_lsn);
                *current = reserve(
                    media,
                    &current,
                    (!sealed).then_some(segment),
                    current.checkpoint_lsn,
                    epoch,
                )?;
                self.durable_epoch.store(epoch.get(), Ordering::Release);
            }
        }
        Ok(())
    }

    pub(crate) fn issuer(&self) -> u64 {
        self.open
    }

    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, Manifest>, Error> {
        let current = self
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.health.check()?;
        Ok(current)
    }

    /// Enter without WAL leadership or its lock. Sample under the manifest
    /// guard so one publication covers cohorts synced while we waited.
    /// The WAL guard is released by synced_through before any media I/O.
    pub(crate) fn cover(
        &self,
        media: &dyn Media,
        wal: &WalLog,
        requested: u64,
    ) -> Result<Coverage, Error> {
        let mut current = self.lock()?;
        let synced = wal.synced_through();
        if synced < requested {
            return Err(Error::ForeignCommit);
        }
        self.health.check()?;
        if current.durable_through < requested {
            let result = current
                .encode_through(synced)
                .and_then(|bytes| media.atomic_replace(MANIFEST_NAME, &bytes));
            if let Err(error) = result {
                self.health.fuse(&error);
                return Err(error);
            }
            current.durable_through = synced;
        }
        self.health.check()?;
        Ok(Coverage {
            open: self.open,
            through: current.durable_through,
        })
    }
}
