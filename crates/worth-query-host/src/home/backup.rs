use super::{HomeConfig, Lowered, ProducerRegistry};
use crate::Error;
use std::marker::PhantomData;
use std::path::Path;
use worth_id::HomeId;
use worth_query_decl::{BranchAuthorization, ProgramDecl, WorthProgram};
use worth_relational::{CheckpointReport, Schema};
use worth_store::{BackupId, BackupReceipt, RecoveryLimits};

pub(crate) fn lower(
    program: &ProgramDecl,
    authorization: &BranchAuthorization,
    config: &HomeConfig,
    producers: &ProducerRegistry,
) -> Result<Lowered, Error> {
    config.check(program)?;
    let governed = program.governed(authorization);
    let outputs = |layouts: &_| producers.outputs(program, layouts);
    Lowered::lower(
        program,
        governed.policy().clone(),
        (config.transitions, &outputs),
    )
}

pub(crate) fn release(program: &ProgramDecl, deployment: [u8; 32]) -> [u8; 32] {
    worth_relational::recovery_release(program.name(), program.version(), deployment)
}

pub struct InstalledRelease<P> {
    home: HomeId,
    deployment: [u8; 32],
    release: [u8; 32],
    schema: Schema,
    program: PhantomData<fn() -> P>,
}

impl<P: WorthProgram> InstalledRelease<P> {
    pub(crate) fn new(
        config: &HomeConfig,
        producers: &ProducerRegistry,
        deployment: [u8; 32],
    ) -> Result<Self, Error> {
        let program = P::declaration()?;
        let lowered = lower(&program, &P::authorization(), config, producers)?;
        Ok(Self {
            home: config.home,
            deployment,
            release: release(&program, deployment),
            schema: lowered.schema,
            program: PhantomData,
        })
    }
}

pub struct BackupArchive(pub(super) worth_store::BackupArchive);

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
}

pub struct VerifiedBase<'a> {
    _archive: &'a BackupArchive,
    chain: VerifiedChain,
    limits: RecoveryLimits,
}

impl VerifiedBase<'_> {
    pub fn point(&self) -> Result<RecoveryPoint, Error> {
        Ok(self.chain.point(self.chain.base().receipt().cut.through)?)
    }
    pub(crate) fn prefix(&self) -> Result<VerifiedPrefix<'_>, Error> {
        let point = self.point()?;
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
        Ok(worth_relational::inspect_checkpoint(
            self.chain.base(),
            release.home,
            release.deployment,
            release.release,
            &release.schema,
            limits,
        )?)
    }
}

use worth_store::{RangeReceipt, RecoveryPoint, VerifiedChain};
use worth_value::Timestamp;

pub struct Coverage<'a> {
    archive: &'a BackupArchive,
    chain: VerifiedChain,
    limits: RecoveryLimits,
}

pub struct VerifiedPrefix<'a> {
    pub(crate) chain: &'a VerifiedChain,
    pub(crate) point: RecoveryPoint,
    pub(crate) limits: RecoveryLimits,
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimeSelection {
    pub point: RecoveryPoint,
    pub high_water: Timestamp,
    pub first_lsn: u64,
    pub last_lsn: u64,
    pub next: Option<Timestamp>,
}

impl BackupArchive {
    pub fn pin_base(&mut self, base: BackupId, retain: bool) -> Result<(), Error> {
        Ok(self.0.pin_base(base, retain)?)
    }

    pub fn availability(
        &self,
        tip: RangeReceipt,
        limits: RecoveryLimits,
    ) -> crate::ArchiveCoverage {
        self.0.availability(tip, limits)
    }
    pub fn coverage(
        &self,
        tip: RangeReceipt,
        limits: RecoveryLimits,
    ) -> Result<Coverage<'_>, Error> {
        let chain = self.0.verify_chain(tip, limits)?;
        // Admit every logged delta now, including those beyond a later selection.
        for mark in worth_relational::authority_marks(&chain) {
            mark?;
        }
        Ok(Coverage {
            archive: self,
            chain,
            limits,
        })
    }
}

impl Coverage<'_> {
    /// Produce a detached signing request at an immutable range boundary.
    pub fn anchor_request(
        &self,
        previous: Option<&crate::AnchorRequest>,
        end: u64,
        signer: crate::AuditSigner,
        rollover: Option<BackupId>,
    ) -> Result<crate::AnchorRequest, Error> {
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
        interval: crate::AuditInterval,
        out: &mut impl std::io::Write,
    ) -> Result<crate::AnchorRequest, Error> {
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
        let base = self.chain.base().receipt().cut.through;
        let mut value = None;
        let mut first_lsn = base;
        let mut last_lsn = base;
        let mut next = None;
        for (index, mark) in worth_relational::authority_marks(&self.chain).enumerate() {
            let mark = mark?;
            if mark > time {
                next = Some(Timestamp::from_unix_micros(mark));
                break;
            }
            last_lsn = base + worth_id::usize_to_u64(index);
            if value != Some(mark) {
                first_lsn = last_lsn;
            }
            value = Some(mark);
        }
        let high = value.ok_or(Error::OutsideCoverage)?;
        if next.is_none() && high < time {
            return Err(Error::OutsideCoverage);
        }
        Ok(TimeSelection {
            point: self.at_lsn(last_lsn)?,
            first_lsn,
            last_lsn,
            high_water: Timestamp::from_unix_micros(high),
            next,
        })
    }
    pub fn select(&self, point: RecoveryPoint) -> Result<VerifiedPrefix<'_>, Error> {
        drop(self.chain.selected(point)?);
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
    ) -> Result<worth_relational::PrefixReport, Error> {
        Ok(worth_relational::inspect_prefix(
            self.chain,
            self.point,
            release.home,
            (release.deployment, release.release),
            &release.schema,
            limits,
        )?)
    }
}

pub fn audit_publications(chain: &VerifiedChain) -> Result<Vec<crate::AuditPublication>, Error> {
    Ok(worth_relational::audit_publications(chain)?)
}

/// Optional semantic pass requires a locally installed program.
pub fn inspect_audit<P>(
    chain: &VerifiedChain,
    end: u64,
    release: &InstalledRelease<P>,
    limits: RecoveryLimits,
) -> Result<worth_relational::PrefixReport, Error> {
    VerifiedPrefix {
        chain,
        point: chain.point(end)?,
        limits,
    }
    .inspect(release, limits)
}
