//! Use the same range inventory and successor namespace as standalone
//! archives. The voter base is anchored at the exact committed digest.
use super::{usize_to_u64, BackupArchive, Error, LeWriter, Pending, RangeReceipt};
use crate::{ArchiveState, BlobCharges, ClusterLeaderToken, RecoveryLimits, Voter};

impl crate::BackupReceipt {
    pub fn voter_tip(self, archive: crate::ArchiveId) -> Result<RangeReceipt, Error> {
        if self.voter_prefix.is_none() || self.issued != Some((self.id, self.cut)) {
            return Err(Error::ArchiveState);
        }
        Ok(self.initial(archive))
    }
}
impl BackupArchive {
    pub fn voter_step(
        &mut self,
        voter: &Voter,
        token: &ClusterLeaderToken,
        prev: RangeReceipt,
        through: u64,
        limits: RecoveryLimits,
    ) -> Result<RangeReceipt, Error> {
        let chain = self.verify_chain(prev, limits)?;
        let base = chain.base().receipt();
        let g = voter.genesis()?;
        if base.voter_prefix.is_none()
            || (base.cut.home, base.cut.lineage, base.cut.release) != (g.home, g.lineage, g.release)
        {
            return Err(Error::ArchiveDiverged);
        }
        voter.authorize(token)?;
        // Recover a lost reply before asking for the previous coordinate.
        // The local ACK and checkpoint may already have retired that WAL.
        if let Some(existing) = self.successor(base, prev)? {
            let next = existing.receipt(prev);
            if next.through() > through {
                return Err(Error::ArchiveDiverged);
            }
            let verified = self.verify_chain(next, limits)?;
            voter.verify_tip(token, &verified)?;
            return Ok(next);
        }
        voter.verify_tip(token, &chain)?;
        if through == prev.through {
            return Ok(prev);
        }
        let end = through;
        let count = end
            .checked_sub(prev.through)
            .ok_or(Error::ArchiveDiverged)?;
        if count == 0 || count > limits.max_entries {
            return Err(Error::OutsideCoverage);
        }
        let mut bundle = LeWriter::default();
        let mut refs = BlobCharges::new();
        let mut size = 0u64;
        let mut prefix = prev.prefix;
        for lsn in prev.through + 1..=end {
            let (frame, point, objects) = voter.archivable(token, lsn)?;
            size = size
                .checked_add(8 + usize_to_u64(frame.len()))
                .ok_or(Error::Exhausted)?;
            super::super::format::check(size, limits.max_bytes)?;
            bundle.u64(usize_to_u64(frame.len())).bytes(&frame);
            refs.extend(objects);
            prefix = point.digest;
        }
        let a = crate::enrollment::Enrollment {
            archive: prev.archive,
            attempt: prev.base.attempt,
            lineage: g.lineage,
            deployment: g.cluster_id,
            release: g.release,
            cut: base.cut.through,
            generation: base.cut.generation,
            state: ArchiveState::Active,
            ack: Some(prev),
            cap: limits.max_logical_bytes,
            max_frames: limits.max_entries,
        };
        let pending = Pending {
            a,
            prev,
            base,
            existing: None,
            end,
            count,
            prefix,
            records: Vec::new(),
            bundle,
            _loan: None,
        };
        let (storage, _) = voter.recovery(token)?;
        let next = self.finish_range(&storage, pending, refs)?;
        let verified = self.verify_chain(next, limits)?;
        voter.verify_tip(token, &verified)?;
        Ok(next)
    }
}

impl Voter {
    pub fn confirm_archive(
        &self,
        archive: &crate::BackupArchive,
        tip: crate::RangeReceipt,
        limits: crate::RecoveryLimits,
    ) -> Result<(), Error> {
        let chain = archive.verify_chain(tip, limits)?;
        let coverage = chain.voter_coverage(self.genesis()?, self.status()?.committed.lsn)?;
        self.confirm_chain(coverage)
    }
    fn verify_tip(
        &self,
        token: &ClusterLeaderToken,
        chain: &crate::VerifiedChain,
    ) -> Result<(), Error> {
        let coverage = chain.voter_coverage(self.genesis()?, self.status()?.committed.lsn)?;
        self.verify_coverage(token, coverage)
    }
}

impl crate::ClusterStore {
    /// Only a verified voter archive can release local retention.
    pub fn acknowledge_archive(&mut self, chain: &crate::VerifiedChain) -> Result<(), Error> {
        let coverage =
            chain.voter_coverage(self.archive_genesis(), self.status()?.committed.lsn)?;
        self.confirm_chain(coverage)
    }
}

impl crate::VerifiedChain {
    fn voter_coverage(
        &self,
        g: crate::ClusterGenesis,
        local: u64,
    ) -> Result<Vec<crate::LogCoord>, Error> {
        let base = self.base().receipt();
        if base.voter_prefix.is_none()
            || (base.cut.home, base.cut.lineage, base.cut.release) != (g.home, g.lineage, g.release)
            || self.point(base.cut.through)?.archive_id().is_none()
        {
            return Err(Error::ArchiveDiverged);
        }
        let end = base
            .cut
            .through
            .checked_add(worth_id::usize_to_u64(self.records().len()))
            .ok_or(Error::Exhausted)?;
        // A member at the group origin has no committed entries to cover.
        // Keep only real archive coordinates. Install still requires an
        // exact match with the authenticated group's snapshot.
        let start = if local == 0 {
            base.cut.through
        } else {
            end.min(local)
        };
        let mut coverage = Vec::new();
        for lsn in start..=end {
            let p = self.point(lsn)?;
            coverage.push(crate::LogCoord {
                lsn,
                term: u64::from(p.epoch().unwrap_or(base.cut.epoch)),
                digest: p.prefix_digest(),
            });
        }
        Ok(coverage)
    }
}
