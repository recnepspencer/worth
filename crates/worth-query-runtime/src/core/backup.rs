//! Backup archives, verified checkpoints/prefixes, coverage walks, and
//! installed release descriptors shared across `worth-query-open` and
//! `worth-query-ops`.

use std::marker::PhantomData;
use std::path::Path;

use worth_home::{AuditPublication, CheckpointReport, PrefixReport};
use worth_id::HomeId;
use worth_query_decl::WorthProgram;
use worth_query_settle::SettlementBindings;
use worth_relational::Schema;
use worth_store::{
    AnchorRequest, AuditInterval, AuditSigner, BackupId, BackupReceipt, RangeReceipt,
    RecoveryLimits, RecoveryPoint, VerifiedChain,
};
use worth_value::Timestamp;

use super::{backup_release, Core};
use crate::{Error, HomeConfig};

/// One installed release descriptor for verifying checkpoints and prefixes.
pub struct InstalledRelease<P> {
    home: HomeId,
    deployment: [u8; 32],
    release: [u8; 32],
    schema: Schema,
    program: PhantomData<fn() -> P>,
}

impl<P: WorthProgram> InstalledRelease<P> {
    pub fn new(
        config: &HomeConfig,
        bound: &SettlementBindings,
        deployment: [u8; 32],
    ) -> Result<Self, Error> {
        let (program, lowered) = Core::lower::<P>(config, bound, None)?;
        Ok(Self {
            home: config.engine.id(),
            deployment,
            release: backup_release(&program, deployment),
            schema: lowered.schema().clone(),
            program: PhantomData,
        })
    }
}

/// A durable backup archive on disk.
pub struct BackupArchive(worth_store::BackupArchive);

/// Internal runtime hook: borrow the underlying store archive for backup/archive ops.
pub fn backup_archive_mut(archive: &mut BackupArchive) -> &mut worth_store::BackupArchive {
    &mut archive.0
}

impl BackupArchive {
    pub fn create(path: impl AsRef<Path>) -> Result<Self, Error> {
        Ok(Self(worth_store::BackupArchive::create(path)?))
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Ok(Self(worth_store::BackupArchive::open(path)?))
    }

    pub fn discover(&self, attempt: [u8; 32]) -> Result<Option<BackupId>, Error> {
        Ok(self.0.discover(attempt)?)
    }

    pub fn confirm_completion(
        &mut self,
        expected: BackupId,
        limits: RecoveryLimits,
    ) -> Result<BackupReceipt, Error> {
        Ok(self.0.confirm_completion(expected, limits)?)
    }

    pub fn verify(
        &self,
        expected: BackupId,
        limits: RecoveryLimits,
    ) -> Result<VerifiedBase<'_>, Error> {
        Ok(VerifiedBase {
            _archive: self,
            chain: self.0.verify_base(expected, limits)?,
            limits,
        })
    }

    pub fn coverage(
        &self,
        tip: RangeReceipt,
        limits: RecoveryLimits,
    ) -> Result<Coverage<'_>, Error> {
        let chain = self.0.verify_chain(tip, limits)?;
        let marks = worth_home::authority_marks(&chain)?;
        Ok(Coverage {
            archive: self,
            chain,
            marks,
            limits,
        })
    }
}

/// A verified backup checkpoint ready to inspect or restore.
pub struct VerifiedBase<'a> {
    _archive: &'a BackupArchive,
    chain: VerifiedChain,
    limits: RecoveryLimits,
}

impl VerifiedBase<'_> {
    pub fn prefix(&self) -> Result<VerifiedPrefix<'_>, Error> {
        let point = self.chain.point(self.chain.base().receipt().cut.through)?;
        Ok(VerifiedPrefix {
            chain: &self.chain,
            point,
            limits: self.limits,
        })
    }

    pub fn inspect<P>(
        &self,
        release: &InstalledRelease<P>,
        limits: RecoveryLimits,
    ) -> Result<CheckpointReport, Error> {
        Ok(worth_home::inspect_checkpoint(
            self.chain.base(),
            release.home,
            release.deployment,
            release.release,
            &release.schema,
            limits,
        )?)
    }
}

/// A verified archive range over which audit exports and recovery points can be chosen.
pub struct Coverage<'a> {
    archive: &'a BackupArchive,
    chain: VerifiedChain,
    marks: Vec<i64>,
    limits: RecoveryLimits,
}

/// A verified archive prefix ending at `point`.
pub struct VerifiedPrefix<'a> {
    chain: &'a VerifiedChain,
    point: RecoveryPoint,
    limits: RecoveryLimits,
}

/// Internal runtime hook: unpack a verified prefix for recovery/isolation.
pub fn verified_prefix_parts<'a>(
    prefix: &VerifiedPrefix<'a>,
) -> (&'a VerifiedChain, RecoveryPoint, RecoveryLimits) {
    (prefix.chain, prefix.point, prefix.limits)
}

/// Result of selecting a recovery point by high-water authority timestamp.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimeSelection {
    pub point: RecoveryPoint,
    pub high_water: Timestamp,
    pub first_lsn: u64,
    pub last_lsn: u64,
    pub next: Option<Timestamp>,
}

impl Coverage<'_> {
    /// Return every publication after the base through the verified tip in WAL order,
    /// including edits to branches that have since been deleted.
    pub fn publications(&self) -> Result<Vec<AuditPublication>, Error> {
        audit_publications(&self.chain).map_err(|(_, error)| error)
    }

    /// Produce a detached signing request at an immutable range boundary.
    pub fn anchor_request(
        &self,
        previous: Option<&AnchorRequest>,
        end: u64,
        signer: AuditSigner,
        rollover: Option<BackupId>,
    ) -> Result<AnchorRequest, Error> {
        let next = rollover
            .map(|id| self.archive.0.verify(id, self.limits))
            .transpose()?;
        Ok(self
            .chain
            .anchor_request(previous, end, signer, next.map(|c| c.receipt()))?)
    }

    /// Only whole-archive custody may obtain unprojected original WAL evidence.
    pub fn export_audit(
        &self,
        interval: AuditInterval,
        out: &mut impl std::io::Write,
    ) -> Result<AnchorRequest, Error> {
        Ok(self
            .archive
            .0
            .export_audit(&self.chain, interval, &mut |bytes| out.write_all(bytes))?)
    }

    pub fn at_lsn(&self, inclusive: u64) -> Result<RecoveryPoint, Error> {
        Ok(self.chain.point(inclusive)?)
    }

    pub fn at_high_water(&self, time: Timestamp) -> Result<TimeSelection, Error> {
        let time = time.unix_micros();
        if self.marks.last().is_none_or(|last| time > *last) {
            return Err(worth_store::Error::OutsideCoverage.into());
        }
        let end = self.marks.partition_point(|value| *value <= time);
        let index = end
            .checked_sub(1)
            .ok_or(worth_store::Error::OutsideCoverage)?;
        let value = *self
            .marks
            .get(index)
            .ok_or(worth_store::Error::OutsideCoverage)?;
        let first = self.marks.partition_point(|v| *v < value);
        let base = self.chain.base().receipt().cut.through;
        let last_lsn = base + worth_id::usize_to_u64(index);
        Ok(TimeSelection {
            point: self.at_lsn(last_lsn)?,
            first_lsn: base + worth_id::usize_to_u64(first),
            last_lsn,
            high_water: Timestamp::from_unix_micros(value),
            next: self
                .marks
                .get(end)
                .copied()
                .map(Timestamp::from_unix_micros),
        })
    }

    pub fn select(&self, point: RecoveryPoint) -> Result<VerifiedPrefix<'_>, Error> {
        self.chain.selected(point)?;
        Ok(VerifiedPrefix {
            chain: &self.chain,
            point,
            limits: self.limits,
        })
    }
}

impl VerifiedPrefix<'_> {
    pub fn inspect<P>(
        &self,
        release: &InstalledRelease<P>,
        limits: RecoveryLimits,
    ) -> Result<PrefixReport, Error> {
        Ok(worth_home::inspect_prefix(
            self.chain,
            self.point,
            release.home,
            (release.deployment, release.release),
            &release.schema,
            limits,
        )?)
    }
}

pub fn audit_publications(chain: &VerifiedChain) -> Result<Vec<AuditPublication>, (u64, Error)> {
    worth_home::audit_publications(chain).map_err(|(lsn, error)| (lsn, error.into()))
}

/// Optional semantic pass requires a locally installed program.
pub fn inspect_audit<P>(
    chain: &VerifiedChain,
    end: u64,
    release: &InstalledRelease<P>,
    limits: RecoveryLimits,
) -> Result<PrefixReport, Error> {
    VerifiedPrefix {
        chain,
        point: chain.point(end)?,
        limits,
    }
    .inspect(release, limits)
}
