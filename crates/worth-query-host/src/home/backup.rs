use super::{HomeConfig, Lowered, ProducerRegistry};
use crate::Error;
use std::marker::PhantomData;
use std::path::Path;
use worth_id::{Derivation, Domain, HomeId};
use worth_query_decl::{BranchAuthorization, ProgramDecl, WorthProgram};
use worth_relational::{CheckpointReport, Schema};
use worth_store::{BackupId, BackupReceipt, RecoveryLimits};

pub(super) fn lower(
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

pub(super) fn release(program: &ProgramDecl, deployment: [u8; 32]) -> [u8; 32] {
    Derivation::new(Domain::RecoveryBase)
        .framed(b"release")
        .fixed(&deployment)
        .framed(program.name().as_bytes())
        .fixed(&program.version().to_le_bytes())
        .finish()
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
    ) -> Result<VerifiedBase, Error> {
        Ok(VerifiedBase(self.0.verify(expected, limits)?))
    }
}

pub struct VerifiedBase(worth_store::VerifiedCheckpoint);

impl VerifiedBase {
    pub fn inspect<P>(
        &self,
        release: &InstalledRelease<P>,
        limits: RecoveryLimits,
    ) -> Result<CheckpointReport, Error> {
        Ok(worth_relational::inspect_checkpoint(
            &self.0,
            release.home,
            release.deployment,
            release.release,
            &release.schema,
            limits,
        )?)
    }
}
