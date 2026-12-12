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
            self.verify_chain(next, limits)?;
            // The first attempt may have lost its namespace sync.
            self.media.sync_namespace("")?;
            voter.authorize(token)?;
            voter.verify_tip(next.through(), next.prefix_digest())?;
            return Ok(next);
        }
        voter.verify_tip(prev.through(), prev.prefix_digest())?;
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
        self.verify_chain(next, limits)?;
        voter.authorize(token)?;
        voter.verify_tip(next.through(), next.prefix_digest())?;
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
        let base = chain.base().receipt();
        let g = self.genesis()?;
        if base.voter_prefix.is_none()
            || (base.cut.home, base.cut.lineage, base.cut.release) != (g.home, g.lineage, g.release)
        {
            return Err(Error::ArchiveDiverged);
        }
        let local = self.status()?.committed;
        if tip.through() <= local.lsn {
            return self.verify_tip(tip.through(), tip.prefix_digest());
        }
        let coordinate = |lsn| -> Result<crate::LogCoord, Error> {
            let p = chain.point(lsn)?;
            Ok(crate::LogCoord {
                lsn,
                term: u64::from(p.epoch().unwrap_or(base.cut.epoch)),
                digest: p.prefix_digest(),
            })
        };
        if coordinate(local.lsn)? != local {
            return Err(Error::ArchiveDiverged);
        }
        self.verify_extension(local, coordinate(tip.through())?)
    }
}
