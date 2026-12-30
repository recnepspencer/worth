use super::{HomeConfig, Lowered, ProducerRegistry};
use crate::rules::RuleRegistry;
use crate::Error;
use std::marker::PhantomData;
use std::path::Path;
use worth_home::CheckpointReport;
use worth_id::HomeId;
use worth_query_decl::{BranchAuthorization, ProgramDecl, WorthProgram};
use worth_relational::Schema;
use worth_store::{BackupId, BackupReceipt, RecoveryLimits};

pub(crate) fn lower(
    program: &ProgramDecl,
    authorization: &BranchAuthorization,
    config: &HomeConfig,
    (producers, rules): (&ProducerRegistry, &RuleRegistry),
) -> Result<Lowered, Error> {
    config.check(program)?;
    rules.admit(program)?;
    let governed = program.governed(authorization);
    let outputs = |layouts: &_, indexes: &_| producers.outputs(program, layouts, indexes);
    Lowered::lower(
        program,
        governed.policy().clone(),
        producers.settlement.clone(),
        producers.recipes.clone(),
        &producers.reductions,
        (config.transitions, &outputs, rules),
    )
}

pub(crate) fn release(program: &ProgramDecl, deployment: [u8; 32]) -> [u8; 32] {
    worth_home::recovery_release(program.name(), program.version(), deployment)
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
        bound: (&ProducerRegistry, &RuleRegistry),
        deployment: [u8; 32],
    ) -> Result<Self, Error> {
        let program = ProgramDecl::of::<P>()?;
        let lowered = lower(&program, &P::authorization(), config, bound)?;
        Ok(Self {
            home: config.engine.id(),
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
    pub(crate) fn prefix(&self) -> Result<VerifiedPrefix<'_>, Error> {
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

use worth_store::{RangeReceipt, RecoveryPoint, VerifiedChain};
use worth_value::Timestamp;

pub struct Coverage<'a> {
    archive: &'a BackupArchive,
    chain: VerifiedChain,
    marks: Vec<i64>,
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

impl Coverage<'_> {
    /// Return every publication after the base through the verified tip in WAL order,
    /// including edits to branches that have since been deleted.
    pub fn publications(&self) -> Result<Vec<crate::AuditPublication>, Error> {
        audit_publications(&self.chain)
    }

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
    ) -> Result<worth_home::PrefixReport, Error> {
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

pub fn audit_publications(chain: &VerifiedChain) -> Result<Vec<crate::AuditPublication>, Error> {
    Ok(worth_home::audit_publications(chain)?)
}

/// Optional semantic pass requires a locally installed program.
pub fn inspect_audit<P>(
    chain: &VerifiedChain,
    end: u64,
    release: &InstalledRelease<P>,
    limits: RecoveryLimits,
) -> Result<worth_home::PrefixReport, Error> {
    VerifiedPrefix {
        chain,
        point: chain.point(end)?,
        limits,
    }
    .inspect(release, limits)
}
