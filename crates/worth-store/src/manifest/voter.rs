//! Durable election state. No runtime role or grant survives reopening.
use crate::little_endian::{LeReader, LeWriter};
use crate::{BlobId, Error};
use worth_id::{AuditStream, Derivation, Domain, HomeId};

pub type MemberKey = [u8; 32];
pub type ClusterId = [u8; 32];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoreRole {
    Standalone,
    ClusterVoter,
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClusterGenesis {
    pub home: HomeId,
    pub lineage: [u8; 32],
    pub release: [u8; 32],
    pub cluster_id: ClusterId,
    pub members: [MemberKey; 3],
    /// Independent custody pins, in the same order as the member keys.
    pub witnesses: [[u8; 32]; 3],
    pub epoch_floor: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClusterConfig {
    pub(crate) genesis: ClusterGenesis,
    pub(crate) local: MemberKey,
    pub(crate) digest: [u8; 32],
}

impl ClusterConfig {
    /// Provisioning supplies a fresh lineage and unique, non-rollbackable identity.
    pub fn new(genesis: ClusterGenesis, local: MemberKey) -> Result<Self, Error> {
        let [a, b, c] = genesis.members;
        let [x, y, z] = genesis.witnesses;
        if x == y
            || y == z
            || x == z
            || genesis.witnesses.contains(&[0; 32])
            || a == [0; 32]
            || a >= b
            || b >= c
            || !genesis.members.contains(&local)
            || genesis.lineage == [0; 32]
            || genesis.cluster_id == [0; 32]
        {
            return Err(Error::InvalidConfig {
                reason: "invalid fixed cluster membership or lineage",
            });
        }
        let digest = Derivation::new(Domain::ClusterGenesis)
            .fixed(&genesis.home.to_bytes())
            .fixed(&genesis.lineage)
            .fixed(&genesis.release)
            .fixed(&genesis.cluster_id)
            .fixed(&a)
            .fixed(&b)
            .fixed(&c)
            .fixed(&x)
            .fixed(&y)
            .fixed(&z)
            .fixed(&genesis.epoch_floor.to_le_bytes())
            .finish();
        Ok(Self {
            genesis,
            local,
            digest,
        })
    }

    pub fn config_digest(self) -> [u8; 32] {
        self.digest
    }
    pub(crate) fn stream(self) -> AuditStream {
        AuditStream::new(
            self.genesis.home,
            self.genesis.lineage,
            self.genesis.release,
        )
    }
    pub(crate) fn origin(self) -> LogCoord {
        LogCoord {
            lsn: 0,
            term: u64::from(self.genesis.epoch_floor),
            digest: self.stream().start(self.digest, 0),
        }
    }
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LogCoord {
    pub lsn: u64,
    pub term: u64,
    pub digest: [u8; 32],
}

impl LogCoord {
    pub(crate) fn write(self, w: &mut LeWriter) {
        w.u64(self.lsn).u64(self.term).bytes(&self.digest);
    }
    pub(crate) fn read(r: &mut LeReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            lsn: r.u64()?,
            term: r.u64()?,
            digest: r.array()?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct VoterState {
    pub(crate) config: ClusterConfig,
    pub(crate) term: u64,
    // Local blob lease namespace, never a WAL stamp.
    pub(crate) lease_epoch: u32,
    pub(crate) revision: u64,
    pub(crate) voted_for: Option<MemberKey>,
    pub(crate) committed: LogCoord,
    pub(crate) snapshot_boundary: LogCoord,
    pub(crate) image: Option<BlobId>,
    pub(crate) snapshot_floor: u64,
    pub(crate) authority_floor: u64,
    pub(crate) pending_trim: Option<LogCoord>,
    pub(crate) archive_cap: u64,
    pub(crate) archived: Option<LogCoord>,
}

impl VoterState {
    pub(crate) fn new(config: ClusterConfig) -> Self {
        let origin = config.origin();
        Self {
            config,
            term: origin.term,
            lease_epoch: 0,
            revision: 0,
            voted_for: None,
            committed: origin,
            snapshot_boundary: origin,
            image: None,
            snapshot_floor: 0,
            authority_floor: 0,
            pending_trim: None,
            archive_cap: 0,
            archived: None,
        }
    }
    pub(super) fn write(&self, w: &mut LeWriter) {
        let g = self.config.genesis;
        w.bytes(&g.lineage)
            .bytes(&g.release)
            .bytes(&g.cluster_id)
            .u32(g.epoch_floor);
        for key in g.members {
            w.bytes(&key);
        }
        for pin in g.witnesses {
            w.bytes(&pin);
        }
        w.bytes(&self.config.local)
            .bytes(&self.config.digest)
            .u64(self.term)
            .u32(self.lease_epoch)
            .u64(self.revision)
            .bytes(&self.voted_for.unwrap_or_default());
        self.committed.write(w);
        self.snapshot_boundary.write(w);
        if let Some(id) = self.image {
            w.bytes(&id.to_bytes());
        }
        w.u64(self.snapshot_floor)
            .u64(self.authority_floor)
            .u64(self.archive_cap);
        for coord in [self.pending_trim, self.archived] {
            w.u8(u8::from(coord.is_some()));
            if let Some(point) = coord {
                point.write(w);
            }
        }
    }
    pub(super) fn read(r: &mut LeReader<'_>, home: HomeId) -> Result<Self, Error> {
        let bad = || Error::corrupt("manifest", 0, "invalid voter state");
        let g = ClusterGenesis {
            home,
            lineage: r.array()?,
            release: r.array()?,
            cluster_id: r.array()?,
            epoch_floor: r.u32()?,
            members: [r.array()?, r.array()?, r.array()?],
            witnesses: [r.array()?, r.array()?, r.array()?],
        };
        let config = ClusterConfig::new(g, r.array()?)?;
        r.expect(&config.digest, "cluster genesis mismatch")?;
        let term = r.u64()?;
        let lease_epoch = r.u32()?;
        let revision = r.u64()?;
        let vote = r.array()?;
        let voted_for = (vote != [0; 32]).then_some(vote);
        let committed = LogCoord::read(r)?;
        let snapshot_boundary = LogCoord::read(r)?;
        let image = if snapshot_boundary.lsn > 0 {
            Some(BlobId::from_bytes(r.array()?))
        } else {
            None
        };
        let snapshot_floor = r.u64()?;
        let authority_floor = r.u64()?;
        let archive_cap = r.u64()?;
        let mut optional = || match r.u8()? {
            0 => Ok(None),
            1 => Ok(Some(LogCoord::read(r)?)),
            _ => Err(bad()),
        };
        let pending_trim = optional()?;
        let archived = optional()?;
        if archived.is_some() != (archive_cap > 0)
            || snapshot_floor > authority_floor
            || voted_for.is_some_and(|v| !g.members.contains(&v))
            || snapshot_boundary.lsn > committed.lsn
            || snapshot_boundary.term > committed.term
            || committed.term > term
            || snapshot_boundary.term < u64::from(g.epoch_floor)
            || (snapshot_boundary.lsn == 0 && snapshot_boundary != config.origin())
            || pending_trim
                .is_some_and(|p| p.lsn < committed.lsn || p.term < committed.term || p.term > term)
            || archived.is_some_and(|p| p.lsn < snapshot_boundary.lsn || p.lsn > committed.lsn)
        {
            return Err(bad());
        }
        Ok(Self {
            config,
            term,
            lease_epoch,
            revision,
            voted_for,
            committed,
            snapshot_boundary,
            image,
            snapshot_floor,
            authority_floor,
            pending_trim,
            archive_cap,
            archived,
        })
    }
}
