use super::{ClusterStore, Role};
use crate::manifest::MANIFEST_NAME;
use crate::{BlobId, Error, LogCoord, MemberKey};

/// Descriptor of a complete, content-addressed checkpoint image. The
/// application codec supplies a self-contained image including its pages
/// and blob closure. Stage the exact bytes locally before installation.
#[derive(Clone, Copy, Debug)]
pub struct ClusterSnapshot {
    pub(super) config: [u8; 32],
    pub(super) source: MemberKey,
    pub(super) point: LogCoord,
    pub(super) floor: u64,
    pub(super) image: BlobId,
}
impl ClusterSnapshot {
    pub fn point(self) -> LogCoord {
        self.point
    }
    pub fn image(self) -> BlobId {
        self.image
    }
    pub fn authority_floor(self) -> u64 {
        self.floor
    }
}

impl ClusterStore {
    pub fn archive_cap(&self) -> Option<u64> {
        self.durable.archived.map(|_| self.durable.archive_cap)
    }
    /// Start a local retention hold at the existing checkpoint boundary.
    pub fn enroll_archive(&mut self, cap: u64) -> Result<(), Error> {
        self.health.check()?;
        if self.durable.archived.is_some() {
            return Err(Error::ArchiveState);
        }
        if cap == 0 {
            return Err(Error::ArchivePressure);
        }
        self.durable.archive_cap = cap;
        self.durable.archived = Some(self.durable.snapshot_boundary);
        // Rebuild the existing WAL budget and pins before accepting work.
        if let Err(error) = self.restore_hold() {
            self.durable.archived = None;
            self.durable.archive_cap = 0;
            self.storage.wal.end_hold();
            return Err(error);
        }
        self.persist()
    }
    /// The trusted archive owner presents its freshly verified external
    /// prefix. A reboot or leadership change invalidates that observation.
    pub fn acknowledge_archive(&mut self, point: LogCoord) -> Result<(), Error> {
        self.health.check()?;
        let prior = self.durable.archived.ok_or(Error::ArchiveState)?;
        if point.lsn < prior.lsn
            || point.lsn > self.durable.committed.lsn
            || self.coord(point.lsn)? != point
        {
            return Err(Error::ArchiveDiverged);
        }
        self.durable.archived = Some(point);
        self.persist()?;
        self.storage.wal.acknowledged(point.lsn);
        self.archive_verified = Some((point, point));
        Ok(())
    }
    pub fn snapshot(&mut self, applied: LogCoord, image: &[u8]) -> Result<ClusterSnapshot, Error> {
        self.health.check()?;
        if applied != self.durable.committed || applied.lsn == 0 {
            return Err(Error::OutsideCoverage);
        }
        let image = self.stage(image)?;
        Ok(ClusterSnapshot {
            config: self.durable.config.digest,
            source: self.durable.config.local,
            point: applied,
            floor: self.durable.authority_floor,
            image,
        })
    }
    pub fn installed(&self) -> Result<Option<ClusterSnapshot>, Error> {
        self.health.check()?;
        Ok(self.durable.image.map(|image| ClusterSnapshot {
            config: self.durable.config.digest,
            source: self.durable.config.local,
            point: self.durable.snapshot_boundary,
            floor: self.durable.snapshot_floor,
            image,
        }))
    }
    /// No donor manifest is accepted. Do not derive term or vote from the
    /// checkpoint. A lagging voter first observes the leader's term.
    pub fn install(
        &mut self,
        authenticated: MemberKey,
        snapshot: ClusterSnapshot,
    ) -> Result<(), Error> {
        self.health.check()?;
        let d = self.durable;
        let p = snapshot.point;
        if authenticated != snapshot.source
            || snapshot.config != d.config.digest
            || !d.config.genesis.members.contains(&authenticated)
            || p.term > d.term
            || p.lsn < d.committed.lsn
            || p.term < d.committed.term
            || snapshot.floor < d.authority_floor
            || (p.lsn == d.committed.lsn
                && (p != d.committed || snapshot.floor != d.authority_floor))
            || (p.lsn > d.committed.lsn && !matches!(self.role, Role::Follower(_)))
        {
            return Err(Error::ForeignCommit);
        }
        // The verified range must start at this exact local prefix and
        // end at the donor's coordinate. A future archive tip alone never
        // advances retention or authorizes retirement of an unrelated log.
        if d.archived.is_some() && self.archive_verified != Some((d.committed, p)) {
            return Err(Error::ArchiveBehind);
        }
        self.storage.blobs.verify_object(snapshot.image)?;
        let matches = self.coord(p.lsn) == Ok(p);
        let first = if matches {
            self.storage.wal.seal()?;
            self.storage.wal.retirement(p.lsn).1
        } else {
            // Switch to a fresh segment namespace in the atomic publication.
            // Before it, the old chain is intact. After it, recovery may
            // create the new tip and unlink the entire superseded chain.
            self.storage.wal.after_active()?
        };
        let next = super::VoterState {
            snapshot_boundary: p,
            archived: d.archived.map(|_| p),
            image: Some(snapshot.image),
            committed: p,
            authority_floor: snapshot.floor,
            snapshot_floor: snapshot.floor,
            ..d
        };
        let mut m = self.manifest()?;
        m.voter = Some(Box::new(next));
        m.wal_first_segment = first;
        m.checkpoint_lsn = p.lsn;
        if !matches {
            m.durable_through = p.lsn;
        }
        self.checked(
            self.storage
                .media
                .atomic_replace(MANIFEST_NAME, &m.encode()?),
        )?;
        self.reload(m)?;
        self.archive_verified = d.archived.map(|_| (p, p));
        Ok(())
    }
}
