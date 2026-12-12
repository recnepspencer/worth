use super::{BackupReceipt, BackupRequest, Digest};
use crate::enrollment::Enrollment;
use crate::manifest::{Manifest, MANIFEST_NAME};
use crate::{
    ArchiveEnd, ArchiveId, ArchiveStart, ArchiveState, ArchiveStatus, BlobCharges, Error,
    RangeReceipt, Store,
};
use worth_id::AuditStream;

// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct ArchivePlan {
    pub archive_id: ArchiveId,
    pub request: BackupRequest,
    pub hold_bytes_cap: u64,
    pub max_frames_per_range: u64,
}

impl BackupReceipt {
    pub(super) fn stream(self) -> AuditStream {
        AuditStream::new(self.cut.home, self.cut.lineage, self.cut.release)
    }

    pub(crate) fn base_prefix(self) -> Digest {
        self.stream().start(self.id.digest, self.cut.through)
    }

    pub(super) fn initial(self, archive: ArchiveId) -> RangeReceipt {
        RangeReceipt {
            archive,
            base: self.id,
            through: self.cut.through,
            prefix: self.base_prefix(),
            range: self.id.digest,
            key: [0; 32],
            base_prefix: self.base_prefix(),
        }
    }
}

impl Store {
    pub fn prepare_archive(
        &self,
        plan: ArchivePlan,
        lineage: Digest,
        release: Digest,
    ) -> Result<ArchiveStart<'_>, Error> {
        self.reserve_start(Enrollment {
            archive: plan.archive_id,
            attempt: plan.request.attempt,
            deployment: plan.request.deployment,
            lineage,
            release,
            cut: self.last_lsn().get(),
            generation: 0,
            floor: self.epoch().get(),
            verified: None,
            witness: None,
            drill: None,
            state: ArchiveState::Starting,
            ack: None,
            cap: plan.hold_bytes_cap,
            max_frames: plan.max_frames_per_range,
            limits: plan.request.limits,
        })
    }

    pub fn archive_status(&self) -> Result<Option<ArchiveStatus>, Error> {
        Ok(self
            .manifest
            .lock()?
            .archive
            .map(|a| a.status(self.wal.exposure(a.verified.unwrap_or(a.cut)))))
    }

    /// The relational append gate is closed until the caller takes its
    /// root. Seal now so suffix writers cannot straddle this retirement.
    pub fn seal_archive_cut(&self, tip: u64) -> Result<(), Error> {
        self.check_checkpoint(crate::Lsn::new(tip))?;
        if self.wal.seal()? != tip {
            return Err(Error::ArchiveDiverged);
        }
        Ok(())
    }
    pub fn archive_holding(&self) -> bool {
        self.wal.held().is_some()
    }

    pub fn recover_archive_blobs(&self, lsn: u64, charges: BlobCharges) -> Result<(), Error> {
        let mut charges = charges;
        let enrollment = self.manifest.lock()?.archive;
        if enrollment.is_some_and(|a| a.live() && lsn <= a.ack.map_or(a.cut, RangeReceipt::through))
        {
            self.wal.cover_blobs(charges);
            return Ok(());
        }
        self.wal.uncovered(&mut charges);
        if let Some(archive) = enrollment.filter(|a| a.live())
            && lsn > archive.ack.map_or(archive.cut, RangeReceipt::through)
        {
            let mut damaged = false;
            for (id, len) in charges {
                let one = BlobCharges::from([(id, len)]);
                match self.blobs.pin_charges(&one) {
                    Ok(pins) => {
                        self.wal.restore_charges(lsn, pins)?;
                        damaged |= self.blobs.verify_object(id).is_err();
                    }
                    Err(_) => damaged = true,
                }
            }
            if damaged {
                let mut manifest = self.manifest.lock()?;
                let mut a = manifest.archive.ok_or(Error::ArchiveState)?;
                a.state = ArchiveState::SourceDamaged;
                self.publish_archive(&mut manifest, a)?;
            }
        }
        Ok(())
    }

    /// Compare the held external prefix without holding any source lock.
    pub fn verify_archive(
        &self,
        dst: &super::BackupArchive,
        limits: super::RecoveryLimits,
    ) -> Result<ArchiveStatus, Error> {
        let old = self
            .manifest
            .lock()?
            .archive
            .filter(|a| matches!(a.state, ArchiveState::Active | ArchiveState::CoverageLost))
            .ok_or(Error::ArchiveState)?;
        let tip = old.ack.ok_or(Error::ArchiveState)?;
        let mut a = old;
        let mut last_verified = None;
        let mut inventory = None;
        let result = match dst.check_chain(tip, limits, &mut last_verified) {
            Ok(chain) => {
                if self.wal.needs_inventory() {
                    let mut covered = chain.base().blobs().clone();
                    for range in chain.ranges() {
                        covered.extend(range?.1);
                    }
                    inventory = Some(covered);
                }
                a.state = ArchiveState::Active;
                a.verified = Some(tip.through);
                Ok(())
            }
            Err(cause) => {
                // A failed read or an insufficient budget establishes no
                // new fact about the integrity of the held prefix.
                if matches!(
                    cause,
                    Error::TooLarge { .. } | Error::Crashed | Error::Media { .. }
                ) {
                    return Err(cause);
                }
                a.state = ArchiveState::CoverageLost;
                a.verified = last_verified.map(RangeReceipt::through);
                Err(cause)
            }
        };
        if old != a || inventory.is_some() {
            let mut m = self.manifest.lock()?;
            if m.archive != Some(old) {
                return Err(Error::ArchiveDiverged);
            }
            if old != a {
                self.publish_archive(&mut m, a)?;
            }
            if let Some(covered) = inventory {
                self.wal.replace_coverage(covered);
            }
        }
        result?;
        self.archive_status()?.ok_or(Error::ArchiveState)
    }

    pub(super) fn publish_archive(&self, m: &mut Manifest, a: Enrollment) -> Result<(), Error> {
        let mut next = Manifest {
            archive: Some(a),
            durable_through: m
                .durable_through
                .max(a.ack.map_or(a.cut, RangeReceipt::through)),
            ..m.clone()
        };
        if !a.live() {
            next.spent.insert(a.archive);
        }
        self.media.atomic_replace(MANIFEST_NAME, &next.encode()?)?;
        *m = next;
        Ok(())
    }

    pub fn activate_archive(&self, receipt: &BackupReceipt) -> Result<ArchiveStatus, Error> {
        let mut m = self.manifest.lock()?;
        let mut a = m.archive.filter(|a| a.live()).ok_or(Error::ArchiveState)?;
        let cut = receipt.cut;
        if receipt.issued != Some((receipt.id, cut))
            || cut.home != self.home
            || cut.lineage != a.lineage
            || cut.release != a.release
            || receipt.id.attempt != a.attempt
            || cut.through != a.cut
            || cut.generation != a.generation
        {
            return Err(Error::ArchiveState);
        }
        if let Some(ack) = a.ack {
            if ack.base != receipt.id {
                return Err(Error::ArchiveState);
            }
        } else {
            a.ack = Some(receipt.initial(a.archive));
            a.verified = Some(a.cut);
            if a.state == ArchiveState::Starting {
                a.state = ArchiveState::Active;
            }
            self.publish_archive(&mut m, a)?;
        }
        Ok(a.status(self.wal.exposure(a.verified.unwrap_or(a.cut))))
    }

    /// Switch only after the caller has reloaded the new base in isolation.
    pub fn rotate_archive(
        &self,
        old: RangeReceipt,
        receipt: &BackupReceipt,
        verified: &super::VerifiedCheckpoint,
    ) -> Result<(), Error> {
        let mut m = self.manifest.lock()?;
        let a = m
            .archive
            .filter(|a| a.state == ArchiveState::Active && a.ack == Some(old))
            .ok_or(Error::ArchiveDiverged)?;
        let cut = receipt.cut;
        if receipt.issued != Some((receipt.id, cut))
            || verified.receipt().id != receipt.id
            || cut.home != self.home
            || cut.lineage != a.lineage
            || cut.release != a.release
            || cut.through != old.through
            || cut.generation != m.checkpoint_generation
            || cut.generation <= a.generation
            || receipt.id == old.base
        {
            return Err(Error::ArchiveDiverged);
        }
        let next = RangeReceipt {
            base_prefix: old.prefix,
            prefix: old.prefix,
            ..receipt.initial(a.archive)
        };
        let updated = Enrollment {
            attempt: receipt.id.attempt,
            ack: Some(next),
            generation: cut.generation,
            floor: cut.epoch,
            cut: cut.through,
            drill: Some(cut.through),
            limits: verified.limits,
            witness: None,
            ..a
        };
        self.publish_archive(&mut m, updated)?;
        self.wal.replace_coverage(verified.blobs().clone());
        Ok(())
    }

    pub fn end_archive(
        &self,
        expected: ArchiveId,
        mode: ArchiveEnd,
    ) -> Result<ArchiveStatus, Error> {
        let _guard = self
            .checkpoints
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut m = self.manifest.lock()?;
        let mut a = m
            .archive
            .filter(|a| a.live() && a.archive == expected)
            .ok_or(Error::ArchiveState)?;
        a.state = match mode {
            ArchiveEnd::BreakCoverage => ArchiveState::Broken,
            ArchiveEnd::Drain => {
                if a.state != ArchiveState::Active {
                    return Err(Error::ArchiveState);
                }
                let ack = a.ack.ok_or(Error::ArchiveState)?;
                if ack.through != self.last_lsn().get() {
                    return Err(Error::ArchiveBehind);
                }
                ArchiveState::Drained
            }
        };
        self.publish_archive(&mut m, a)?;
        self.wal.end_hold();
        Ok(a.status((0, 0, 0)))
    }

    pub(super) fn acknowledge(
        &self,
        expected: Enrollment,
        next: RangeReceipt,
        floor: u32,
        blobs: BlobCharges,
    ) -> Result<ArchiveStatus, Error> {
        let mut m = self.manifest.lock()?;
        let a = Enrollment {
            ack: Some(next),
            floor,
            verified: Some(next.through),
            ..expected
        };
        if m.archive == Some(expected) {
            self.publish_archive(&mut m, a)?;
            self.wal.cover_blobs(blobs);
            self.wal.acknowledged(next.through);
        } else if m.archive != Some(a) {
            return Err(Error::ArchiveDiverged);
        }
        Ok(a.status(self.wal.exposure(a.verified.unwrap_or(a.cut))))
    }
}
