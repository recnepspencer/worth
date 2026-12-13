//! One serial voter. Exclusive borrows serialize local durable transitions.
//! Callers exchange owned messages between calls. No callback, timer or peer
//! wait runs under a consensus lock.
mod election;
mod log;
mod replication;
mod snapshot;
mod witness;

use witness::Witness;

pub use election::{ClusterLeaderToken, PreVote, PreVoteRequest, RequestVote, Vote};
pub use replication::{AppendRequest, DurableMatch, QuorumCommitted, ReadIndex};
pub use snapshot::ClusterSnapshot;

use crate::manifest::{Manifest, VoterState, MANIFEST_NAME};
use crate::media::{read_all, Health};
use crate::store::{OpenEpoch, Opening};
use crate::wal::WalLog;
use crate::{BlobId, BlobStore, ClusterConfig, Error, LogCoord, Media, MemberKey, StoreConfig};
use crate::{Store, StoreSource};
use std::sync::Arc;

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
    media: Arc<dyn Media>,
    health: Health,
    config: StoreConfig,
    blobs: BlobStore,
    durable: VoterState,
    witness: Witness,
    probe: Option<u64>,
    first: u64,
    wal: WalLog,
    // Indexed prefix commitments only. Payloads stay in the WAL.
    coords: std::collections::VecDeque<LogCoord>,
    role: Role,
    archive_verified: bool,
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
    /// Enroll a fresh identity on two empty, separately locked devices.
    /// The operator must keep the witness outside backup and rollback domains
    /// and never provision the same member twice. Lost custody requires new
    /// membership. Provisioning cannot upgrade a restored store.
    pub fn provision(
        media: impl Media + 'static,
        witness: impl Media + 'static,
        config: StoreConfig,
        member: ClusterConfig,
    ) -> Result<Self, Error> {
        Self::start(Arc::new(media), Arc::new(witness), config, member, true)
    }
    /// Recover with the independently retained witness. Missing or
    /// divergent custody refuses the entire voter open before any repair.
    pub fn open(
        media: impl Media + 'static,
        witness: impl Media + 'static,
        config: StoreConfig,
        member: ClusterConfig,
    ) -> Result<Self, Error> {
        Self::start(Arc::new(media), Arc::new(witness), config, member, false)
    }
    fn start(
        raw: Arc<dyn Media>,
        witness: Arc<dyn Media>,
        config: StoreConfig,
        member: ClusterConfig,
        create: bool,
    ) -> Result<Self, Error> {
        if config.home != member.genesis.home {
            return Err(refused("cluster home mismatch"));
        }
        let Opening {
            media,
            pending: (mut manifest, mut witness),
            blobs,
            repairs,
            open_wal,
            ..
        } = Store::recovered(StoreSource::Shared(raw), &config, |media, _| {
            let mut manifest = if create {
                if !media.list("")?.is_empty() {
                    return Err(Error::DirectoryOccupied);
                }
                let mut m = Manifest::fresh(config.home);
                m.voter = Some(Box::new(VoterState::new(member)));
                m.epoch = member.genesis.epoch_floor;
                m
            } else {
                Manifest::decode(&read_all(media, MANIFEST_NAME)?)?
            };
            if manifest.voter.as_ref().map(|v| v.config) != Some(member) {
                return Err(refused("voter identity or configuration mismatch"));
            }
            let witness = Witness::bind(witness, media, &manifest, create)?;
            let local = manifest.voter.as_deref_mut().ok_or(Error::ForeignCommit)?;
            local.lease_epoch = local.lease_epoch.checked_add(1).ok_or(Error::Exhausted)?;
            let epochs = OpenEpoch::Voter {
                term: manifest.epoch,
                lease: local.lease_epoch,
            };
            Ok(((manifest, witness), Default::default(), epochs))
        })?;
        let health = media.health();
        let (tip, coords) = log::recover(media.as_ref(), &mut manifest, &blobs)?;
        witness.publish(media.as_ref(), &manifest)?;
        for repair in repairs {
            repair.apply(media.as_ref())?;
        }
        let wal = open_wal(tip);
        let durable = *manifest.voter.ok_or(Error::ForeignCommit)?;
        let store = Self {
            media,
            health,
            config,
            blobs,
            durable,
            witness,
            probe: None,
            first: manifest.wal_first_segment,
            wal,
            coords,
            role: Role::Follower(None),
            archive_verified: false,
            serial: 0,
            pending: None,
            read: None,
        };
        store.restore_hold()?;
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
            durable_through: self.durable.pending_trim.unwrap_or_else(|| self.last()).lsn,
            ..Manifest::fresh(self.config.home)
        })
    }
    fn persist(&mut self) -> Result<(), Error> {
        let m = self.checked(self.manifest())?;
        self.publish_manifest(&m)
    }
    fn publish_manifest(&mut self, m: &Manifest) -> Result<(), Error> {
        let result = self.witness.publish(self.media.as_ref(), m);
        self.checked(result)
    }
    fn checked<T>(&self, result: Result<T, Error>) -> Result<T, Error> {
        if let Err(e) = &result {
            self.health.fuse(e);
        }
        result
    }
    fn reload(&mut self, mut m: Manifest) -> Result<(), Error> {
        let (tip, coords) = self.checked(log::recover(self.media.as_ref(), &mut m, &self.blobs))?;
        if self.durable.pending_trim.is_some() {
            self.publish_manifest(&m)?;
        }
        self.wal.reset_tip(tip);
        self.coords = coords;
        self.durable = *m.voter.ok_or(Error::ForeignCommit)?;
        self.first = m.wal_first_segment;
        self.checked(self.restore_hold())
    }

    /// Transfer immutable dependencies before requesting their WAL match.
    /// No blob GC or standalone publication capability escapes this owner.
    pub fn stage(&mut self, bytes: &[u8]) -> Result<BlobId, Error> {
        self.blobs.put(bytes)
    }
    pub fn object(&self, id: BlobId) -> Result<Vec<u8>, Error> {
        self.blobs.read_all(id)
    }
    pub fn committed_record(&self, lsn: u64) -> Result<Vec<u8>, Error> {
        self.health.check()?;
        if lsn > self.durable.committed.lsn {
            return Err(Error::OutsideCoverage);
        }
        let bytes = self.frame(lsn)?;
        Ok(log::decode(&bytes)?.payload.to_vec())
    }
}
