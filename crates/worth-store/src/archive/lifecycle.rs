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
        }
    }
}

impl Store {
    /// Check an archive plan before publishing an incarnation for its cut.
    pub fn check_archive_start(&self, plan: ArchivePlan) -> Result<(), Error> {
        self.start_generation(
            plan.archive_id,
            plan.max_frames_per_range,
            plan.hold_bytes_cap,
        )
        .map(drop)
    }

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
            state: ArchiveState::Starting,
            ack: None,
            cap: plan.hold_bytes_cap,
            max_frames: plan.max_frames_per_range,
        })
    }

    pub fn archive_status(&self) -> Result<Option<ArchiveStatus>, Error> {
        Ok(self
            .manifest
            .lock()?
            .archive
            .map(|a| a.status(self.wal.held().unwrap_or_default())))
    }

    /// Price a pending cut without assigning LSNs or requiring blob pins.
    /// The WAL rechecks the hold under its assignment lock.
    pub fn check_archive_batch(
        &self,
        records: &[&[u8]],
        charges: &[BlobCharges],
    ) -> Result<(), Error> {
        self.wal.check_hold(records, charges)
    }

    pub fn archive_holding(&self) -> bool {
        self.wal.held().is_some()
    }

    pub fn recover_archive_blobs(&self, lsn: u64, charges: BlobCharges) -> Result<(), Error> {
        if let Some(archive) = self.manifest.lock()?.archive.filter(|a| a.live())
            && lsn > archive.ack.map_or(archive.cut, RangeReceipt::through)
        {
            self.wal
                .restore_charges(lsn, self.blobs.pin_charges(&charges)?)?;
        }
        Ok(())
    }

    fn publish_archive(&self, m: &mut Manifest, a: Enrollment) -> Result<(), Error> {
        let next = Manifest {
            archive: Some(a),
            durable_through: m
                .durable_through
                .max(a.ack.map_or(a.cut, RangeReceipt::through)),
            ..m.clone()
        };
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
            a.state = ArchiveState::Active;
            self.publish_archive(&mut m, a)?;
        }
        Ok(a.status(self.wal.held().unwrap_or_default()))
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
                let ack = a.ack.ok_or(Error::ArchiveState)?;
                if ack.through != self.last_lsn().get() {
                    return Err(Error::ArchiveBehind);
                }
                ArchiveState::Drained
            }
        };
        self.publish_archive(&mut m, a)?;
        self.wal.end_hold();
        Ok(a.status(0))
    }

    pub(super) fn acknowledge(
        &self,
        expected: Enrollment,
        next: RangeReceipt,
    ) -> Result<ArchiveStatus, Error> {
        let mut m = self.manifest.lock()?;
        let a = Enrollment {
            ack: Some(next),
            ..expected
        };
        if m.archive == Some(expected) {
            self.publish_archive(&mut m, a)?;
            self.wal.acknowledged(next.through);
        } else if m.archive != Some(a) {
            return Err(Error::ArchiveDiverged);
        }
        Ok(a.status(self.wal.held().unwrap_or_default()))
    }
}
