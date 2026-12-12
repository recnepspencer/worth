//! One serial voter. Exclusive borrows serialize local durable transitions.
//! Callers exchange owned messages between calls. No callback, timer or peer
//! wait runs under a consensus lock.
mod election;
pub(crate) mod log;
mod maintenance;
mod replication;
mod rounds;
mod snapshot;
mod wire;
mod witness;
pub use log::CommittedEntry;
pub use rounds::Voter;
pub use witness::{VoterSite, VoterWitness};

pub use election::{ClusterLeaderToken, RequestVote, Vote};
pub use replication::{AppendRequest, DurableMatch, QuorumCommitted, ReadIndex};
pub use snapshot::ClusterSnapshot;

use crate::manifest::{Manifest, VoterState, MANIFEST_NAME};
use crate::media::{read_all, Health};
use crate::store::{OpenEpoch, Opening};

use crate::{BlobId, ClusterConfig, Error, LogCoord, Media, MemberKey, StoreConfig};
use crate::{Store, StoreSource};
use std::sync::Arc;

enum Setup {
    Create(Option<u64>),
    Existing,
    Require(Option<u64>),
}

enum Role {
    Follower(Option<MemberKey>),
    Candidate,
    Leader(Arc<()>),
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct ClusterStatus {
    pub local_member: MemberKey,
    pub term: u64,
    pub voted_for: Option<MemberKey>,
    pub last_durable: LogCoord,
    pub committed: LogCoord,
    pub snapshot_boundary: LogCoord,
    pub authority_floor: u64,
    pub archived: Option<LogCoord>,
    pub leader: bool,
}

pub struct ClusterStore {
    storage: Arc<Store>,
    health: Health,
    config: StoreConfig,

    durable: VoterState,
    witness: VoterWitness,
    first: u64,

    // Indexed prefix commitments only. Payloads stay in the WAL.
    coords: std::collections::VecDeque<LogCoord>,
    role: Role,
    archive_verified: Vec<LogCoord>,
    serial: u64,
    pending: Option<(u64, LogCoord)>,
    read: Option<(u64, LogCoord)>,
}

fn refused(reason: &'static str) -> Error {
    Error::InvalidConfig { reason }
}
fn epoch(term: u64) -> Result<u32, Error> {
    u32::try_from(term).map_err(|_| Error::Exhausted)
}

impl ClusterStore {
    /// Never called as recovery fallback. Lost stable media disqualifies
    /// its member identity even if another copy of genesis is available.
    pub fn provision(
        media: impl Media + 'static,
        config: StoreConfig,
        member: VoterSite,
    ) -> Result<Self, Error> {
        Self::start(StoreSource::Shared(Arc::new(media)), config, member, true)
    }
    pub fn open(
        media: impl Media + 'static,
        config: StoreConfig,
        member: VoterSite,
    ) -> Result<Self, Error> {
        Self::start(StoreSource::Shared(Arc::new(media)), config, member, false)
    }
    pub fn start(
        source: StoreSource,
        config: StoreConfig,
        member: VoterSite,
        create: bool,
    ) -> Result<Self, Error> {
        let setup = if create {
            Setup::Create(None)
        } else {
            Setup::Existing
        };
        Self::start_with(source, config, member, setup, None)
    }

    /// The first manifest publishes membership and retention together.
    /// Reopening checks the supplied policy before changing any durable state.
    pub fn start_deployment(
        source: StoreSource,
        config: StoreConfig,
        member: VoterSite,
        mode: crate::DirectoryMode,
        archive: Option<u64>,
    ) -> Result<Self, Error> {
        let setup = match mode {
            crate::DirectoryMode::CreateOnly => Setup::Create(archive),
            crate::DirectoryMode::ExistingOnly => Setup::Require(archive),
        };
        Self::start_with(source, config, member, setup, None)
    }

    /// Offline content repair. Requires the original readable voter manifest
    /// and WAL. Only exact missing/damaged objects can come from the donor.
    /// No vote, term, log coordinate or archive acknowledgement is imported.
    pub fn repair_from(
        media: impl Media + 'static,
        config: StoreConfig,
        member: VoterSite,
        donor: &Self,
    ) -> Result<Self, Error> {
        donor.health.check()?;
        let other = donor.durable.config;
        if member.config.digest != other.digest || member.config.local == other.local {
            return Err(Error::ForeignCommit);
        }
        Self::start_with(
            StoreSource::Shared(Arc::new(media)),
            config,
            member,
            Setup::Existing,
            Some(&donor.storage.blobs),
        )
    }
    fn start_with(
        source: StoreSource,
        config: StoreConfig,
        member: VoterSite,
        setup: Setup,
        donor: Option<&crate::BlobStore>,
    ) -> Result<Self, Error> {
        let VoterSite {
            config: member,
            mut witness,
        } = member;
        if config.home != member.genesis.home {
            return Err(refused("cluster home mismatch"));
        }
        let Opening {
            media,
            pending: mut manifest,
            blobs,
            repairs,
            open_wal,
            pages,
        } = Store::recovered(source, &config, |media, mode| {
            let create = matches!(setup, Setup::Create(_));
            if mode.is_some_and(|m| create != (m == crate::DirectoryMode::CreateOnly)) {
                return Err(refused("voter directory mode"));
            }
            let mut manifest = if let Setup::Create(archive) = setup {
                witness.vacant()?;
                // A killed first atomic_replace can leave only its staging
                // file. Never treat any published state as fresh membership.
                match media.list("")?.as_slice() {
                    [] => {}
                    [name] if name == "manifest.0.tmp" => media.remove(name)?,
                    _ => return Err(Error::DirectoryOccupied),
                }
                let mut m = Manifest::fresh(config.home);
                let mut state = VoterState::new(member);
                if let Some(cap) = archive {
                    state.enroll(cap)?;
                }
                m.voter = Some(Box::new(state));
                m.epoch = member.genesis.epoch_floor;
                media.atomic_replace(MANIFEST_NAME, &m.encode()?)?;
                m
            } else {
                Manifest::decode(&read_all(media, MANIFEST_NAME)?)?
            };
            if manifest.voter.as_ref().map(|v| v.config) != Some(member) {
                return Err(refused("voter identity or configuration mismatch"));
            }
            let local = manifest.voter.as_deref_mut().ok_or(Error::ForeignCommit)?;
            if let Setup::Require(archive) = setup
                && archive != local.archived.map(|_| local.archive_cap)
            {
                return Err(Error::ArchiveState);
            }
            witness.reserve(local)?;
            let epochs = OpenEpoch::Voter {
                term: manifest.epoch,
                lease: local.lease_epoch,
            };
            Ok((manifest, Default::default(), epochs))
        })?;
        let health = media.health();
        let (tip, coords) = log::recover(media.as_ref(), &mut manifest, &blobs, donor)?;
        for repair in repairs {
            repair.apply(media.as_ref())?;
        }
        let wal = open_wal(tip);
        let durable = *manifest.voter.as_deref().ok_or(Error::ForeignCommit)?;
        witness.confirm(&durable)?;
        let first = manifest.wal_first_segment;
        let storage = Arc::new(Store {
            media,
            home: config.home,
            epoch: worth_id::RecoveryEpoch::new(manifest.epoch),
            wal,
            pages,
            blobs,
            checkpoints: Default::default(),
            manifest: crate::manifest::OpenManifest::new(manifest, health.clone()),
        });
        let store = Self {
            storage,
            health,
            config,
            durable,
            witness,
            first,
            coords,
            role: Role::Follower(None),
            archive_verified: Vec::new(),
            serial: 0,
            pending: None,
            read: None,
        };
        store.restore_hold()?;
        store.reclaim_images()?;
        Ok(store)
    }

    pub fn status(&self) -> Result<ClusterStatus, Error> {
        self.health.check()?;
        let d = &self.durable;
        Ok(ClusterStatus {
            local_member: d.config.local,
            term: d.term,
            voted_for: d.voted_for,
            committed: d.committed,
            last_durable: self.last(),
            snapshot_boundary: d.snapshot_boundary,
            authority_floor: d.authority_floor,
            archived: d.archived,
            leader: matches!(self.role, Role::Leader(_)),
        })
    }

    fn last(&self) -> LogCoord {
        self.coords
            .back()
            .copied()
            .unwrap_or(self.durable.snapshot_boundary)
    }
    fn coord(&self, lsn: u64) -> Result<LogCoord, Error> {
        let base = self.durable.snapshot_boundary;
        if lsn == base.lsn {
            return Ok(base);
        }
        let i = lsn
            .checked_sub(base.lsn)
            .and_then(|v| v.checked_sub(1))
            .and_then(|v| usize::try_from(v).ok())
            .ok_or(Error::OutsideCoverage)?;
        self.coords.get(i).copied().ok_or(Error::OutsideCoverage)
    }
    fn manifest(&self) -> Result<Manifest, Error> {
        Ok(Manifest {
            voter: Some(Box::new(self.durable)),
            epoch: epoch(self.durable.term)?,
            wal_first_segment: self.first,
            checkpoint_lsn: self.durable.snapshot_boundary.lsn,
            durable_through: self.last().lsn,
            ..Manifest::fresh(self.config.home)
        })
    }
    fn persist(&mut self) -> Result<(), Error> {
        self.durable.revision =
            self.checked(self.durable.revision.checked_add(1).ok_or(Error::Exhausted))?;
        let result = self
            .manifest()
            .and_then(|m| m.encode())
            .and_then(|bytes| self.storage.media.atomic_replace(MANIFEST_NAME, &bytes));
        self.checked(result)?;
        self.confirm_revision()
    }
    fn confirm_revision(&mut self) -> Result<(), Error> {
        let result = self.witness.confirm(&self.durable);
        self.checked(result)
    }
    fn checked<T>(&self, result: Result<T, Error>) -> Result<T, Error> {
        if let Err(e) = &result {
            self.health.fuse(e);
        }
        result
    }
    fn reload(&mut self, mut m: Manifest) -> Result<(), Error> {
        let next = m.voter.as_deref_mut().ok_or(Error::ForeignCommit)?;
        next.revision = self
            .durable
            .revision
            .checked_add(1)
            .ok_or(Error::Exhausted)?;
        let (tip, coords) = self.checked(log::recover(
            self.storage.media.as_ref(),
            &mut m,
            &self.storage.blobs,
            None,
        ))?;
        self.storage.wal.reset_tip(tip);
        self.coords = coords;
        self.durable = *m.voter.ok_or(Error::ForeignCommit)?;
        self.first = m.wal_first_segment;
        self.confirm_revision()?;
        self.checked(self.restore_hold())
    }

    /// Transfer immutable dependencies before requesting their WAL match.
    /// No blob GC or standalone publication capability escapes this owner.
    pub fn stage(&mut self, bytes: &[u8]) -> Result<BlobId, Error> {
        self.storage.blobs.put(bytes)
    }
    /// Keep the object and its chunks live across checkpoint installation.
    pub fn object_reader(&self, id: BlobId) -> Result<crate::BlobReader, Error> {
        self.storage.blobs.reader(id)
    }
    pub fn object(&self, id: BlobId) -> Result<Vec<u8>, Error> {
        self.storage.blobs.read_all(id)
    }
    pub fn committed_record(&self, lsn: u64) -> Result<Vec<u8>, Error> {
        Ok(self.committed_entry(lsn)?.payload)
    }
}
