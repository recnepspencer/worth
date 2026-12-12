use super::{ClusterStore, Role};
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

impl super::VoterState {
    pub(super) fn enroll(&mut self, cap: u64) -> Result<(), Error> {
        if self.archived.is_some() {
            return Err(Error::ArchiveState);
        }
        crate::wal::WalLog::check_hold_capacity(cap, super::log::ENVELOPE_BYTES + 1)?;
        self.archive_cap = cap;
        self.archived = Some(self.snapshot_boundary);
        Ok(())
    }
}

impl ClusterStore {
    pub fn archive_cap(&self) -> Option<u64> {
        self.durable.archived.map(|_| self.durable.archive_cap)
    }
    /// Start a local retention hold at the existing checkpoint boundary.
    pub fn enroll_archive(&mut self, cap: u64) -> Result<(), Error> {
        self.health.check()?;
        self.durable.enroll(cap)?;
        // Rebuild the existing WAL budget and pins before accepting work.
        if let Err(error) = self.restore_hold() {
            self.durable.archived = None;
            self.durable.archive_cap = 0;
            self.storage.wal.end_hold();
            return Err(error);
        }
        self.persist()
    }
    pub(crate) fn archive_genesis(&self) -> crate::ClusterGenesis {
        self.durable.config.genesis
    }

    pub(crate) fn confirm_chain(&mut self, coverage: Vec<LogCoord>) -> Result<(), Error> {
        self.durable.archived.ok_or(Error::ArchiveState)?;
        self.accept_archive(coverage)
    }

    // The archive owner has verified the range outside consensus locks.
    // Check its anchor again under the lock before recording any evidence.
    pub(super) fn accept_archive(&mut self, coverage: Vec<LogCoord>) -> Result<(), Error> {
        self.health.check()?;
        let local = self.durable.committed;
        let end = coverage.last().ok_or(Error::OutsideCoverage)?.lsn;
        let start = end.min(local.lsn);
        let point = self.coord(start)?;
        // The local hash chain starts at the full genesis configuration
        // digest, binding membership, cluster and epoch as well as lineage.
        if local != self.durable.config.origin() && coverage.first() != Some(&point) {
            return Err(Error::ArchiveDiverged);
        }
        if end > local.lsn
            && (!matches!(self.role, Role::Follower(_)) || self.durable.archived.is_none())
        {
            return Err(Error::ArchiveDiverged);
        }
        if let Some(prior) = self.durable.archived {
            if start < prior.lsn {
                return Err(Error::ArchiveDiverged);
            }
            if end <= local.lsn {
                self.durable.archived = Some(point);
                self.persist()?;
                self.storage.wal.acknowledged(start);
            }
            self.archive_verified = coverage;
        }
        Ok(())
    }
    // A vote changes authority, not the committed history. Only a verified
    // extension needed for follower catch-up can cross that transition.
    // Local compaction still needs fresh confirmation on the next leader.
    pub(super) fn retain_extension(&mut self) {
        let local = self.durable.committed;
        if self
            .archive_verified
            .last()
            .is_none_or(|end| end.lsn <= local.lsn)
            || !self.anchored()
        {
            self.archive_verified.clear();
        }
    }
    fn anchored(&self) -> bool {
        let d = &self.durable;
        d.committed == d.config.origin() || self.covered(d.committed)
    }
    fn covered(&self, point: LogCoord) -> bool {
        self.archive_verified
            .binary_search_by_key(&point.lsn, |p| p.lsn)
            .is_ok_and(|i| self.archive_verified.get(i) == Some(&point))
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
        // Recheck both coordinates at use, even after a term change.
        // At genesis only, the authenticated donor's exact snapshot digest
        // binds the verified range to the group without a local WAL entry.
        if d.archived.is_some() && (!self.anchored() || !self.covered(p)) {
            return Err(Error::ArchiveBehind);
        }
        self.check_floor(snapshot.floor)?;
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
        self.reload(m)?;
        self.checked(self.reclaim_images())
    }

    // Called only after the manifest and all retained WAL dependencies
    // are durable. An interrupted pass repeats on the next open.
    pub(super) fn reclaim_images(&self) -> Result<(), Error> {
        let Some(image) = self.durable.image else {
            return Ok(());
        };
        let mut live = vec![image];
        let base = self.durable.snapshot_boundary.lsn;
        for lsn in base + 1..=self.last().lsn {
            let bytes = self.frame(lsn)?;
            let ids = super::log::decode(&bytes)?.dependencies.as_chunks::<32>().0;
            live.extend(ids.iter().map(|id| BlobId::from_bytes(*id)));
        }
        self.storage.blobs.adopted(live.iter().copied())?;
        self.storage.blobs.reclaim_voter(&live)
    }
}
