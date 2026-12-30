//! Recovery doors: restoring an immutable child from a verified archive,
//! and reopening one, with the same implementations an open lowers with.
use std::sync::Arc;

use worth_home::{LaterAuthority, Restored};
use worth_query_decl::{ProgramDecl, WorthProgram};
use worth_store::StoreSource;

use super::HomeBuilder;
use crate::config::HomeConfig;
use crate::home::{backup, Core};
use crate::schema::Lowered;
use crate::{Error, HomeId, IsolatedHome, RestoreReport, VerifiedBase, VerifiedPrefix};

struct RecoveryProgram {
    program: ProgramDecl,
    lowered: Lowered,
    config: worth_home::HomeConfig,
    identity: (HomeId, [u8; 32], [u8; 32]),
}

impl<P: WorthProgram> HomeBuilder<P> {
    /// Open the published standalone snapshot alongside its writer.
    /// The reader owns no writer lease and cannot publish or run handlers.
    pub fn open_read_only(mut self) -> Result<IsolatedHome<P>, Error> {
        self.bindings.schedules.admit()?;
        let (program, lowered, config) = self.archived()?;
        let path = self.snapshot_path()?;
        let rel = worth_home::Home::open_read_only(path, lowered.schema.clone(), config)?;
        let core = Core::attach(
            rel,
            program,
            Arc::new(lowered),
            self.config,
            self.bindings.installed,
        )?;
        Ok(IsolatedHome::new(core))
    }

    /// The program as a home that runs none of its handlers installs it.
    fn archived(&mut self) -> Result<(ProgramDecl, Lowered, worth_home::HomeConfig), Error> {
        let program = ProgramDecl::of::<P>()?;
        self.bindings.installed.admit(&program)?;
        let bound = (&self.bindings.producers, &self.bindings.rules);
        let lowered = backup::lower(&program, &P::authorization(), &self.config, bound)?;
        let config = (self.config.relational()).archive_program(program.name(), program.version());
        Ok((program, lowered, config))
    }

    fn snapshot_path(&self) -> Result<&std::path::Path, Error> {
        let refused = |reason| Err(Error::unsupported("open_read_only", reason));
        if !matches!(self.owner, Ok(None)) || self.recovery.is_some() {
            return refused("requires an existing standalone home");
        }
        let StoreSource::Directory(path, worth_store::DirectoryMode::ExistingOnly) = &self.source
        else {
            return refused("requires an existing directory");
        };
        Ok(path)
    }

    /// Bind the expected parent and deployment independently of the archive.
    /// The builder's HomeConfig identifies a distinct child.
    #[must_use]
    pub fn recovery_source(mut self, parent: HomeId, deployment: [u8; 32]) -> Self {
        self.recovery = Some((parent, deployment));
        self
    }

    /// Decides what a restore does when the archive withdraws access after
    /// its point, which would otherwise return: undecided, it answers
    /// [`Error::RevokedLater`] and publishes nothing.
    #[must_use]
    pub fn later_authority(mut self, decision: LaterAuthority) -> Self {
        self.later = decision;
        self
    }

    /// Seed exactly the checkpoint, with no later WAL records. A checkpoint
    /// alone cannot tell what its Home revoked after it.
    pub fn restore_isolated(
        self,
        source: VerifiedBase<'_>,
    ) -> Result<(IsolatedHome<P>, RestoreReport), Error> {
        self.restore_through(source.prefix()?)
    }

    /// Seed through the selected inclusive record, without running handlers.
    pub fn restore_through(
        mut self,
        source: VerifiedPrefix<'_>,
    ) -> Result<(IsolatedHome<P>, RestoreReport), Error> {
        let program = self.isolated_program()?;
        let (core, report) = restore(
            self.source,
            self.config,
            program,
            self.bindings.installed,
            (source, self.later),
        )?;
        Ok((IsolatedHome::new(core), report))
    }

    /// Reopen an immutable child without its parent or archive.
    pub fn open_isolated(mut self) -> Result<IsolatedHome<P>, Error> {
        let RecoveryProgram {
            program,
            lowered,
            config,
            identity,
        } = self.isolated_program()?;
        let rel =
            worth_home::Home::open_isolated(self.source, lowered.schema.clone(), config, identity)?;
        let core = Core::attach(
            rel,
            program,
            Arc::new(lowered),
            self.config,
            self.bindings.installed,
        )?;
        Ok(IsolatedHome::new(core))
    }

    fn isolated_program(&mut self) -> Result<RecoveryProgram, Error> {
        if !matches!(self.owner, Ok(None)) {
            return Err(Error::unsupported(
                "initial_owner",
                "recovery preserves the source governance",
            ));
        }
        let (parent, deployment) = self.recovery.ok_or(Error::unsupported(
            "recovery_source",
            "supply the parent Home and deployment",
        ))?;
        let (program, lowered, config) = self.archived()?;
        let release = backup::release(&program, deployment);
        Ok(RecoveryProgram {
            program,
            lowered,
            config,
            identity: (parent, deployment, release),
        })
    }
}

fn restore(
    destination: StoreSource,
    home: HomeConfig,
    recovery: RecoveryProgram,
    installed: crate::home::Installed,
    (source, later): (VerifiedPrefix<'_>, LaterAuthority),
) -> Result<(Arc<Core>, RestoreReport), Error> {
    let RecoveryProgram {
        program,
        lowered,
        config,
        identity,
    } = recovery;
    let restored = worth_home::Home::restore(
        destination,
        lowered.schema.clone(),
        config,
        identity,
        (source.chain, source.point, source.limits),
        later,
    )
    .map_err(|error| restore_error(error, source.point))?;
    let (rel, prefix) = match restored {
        Restored::Child(child, prefix) => (*child, prefix),
        Restored::RevokedLater(found) => return Err(Error::RevokedLater(found)),
    };
    let report = RestoreReport {
        prefix,
        destination: home.engine.id(),
        destination_epoch: rel.epoch().get(),
        release: identity.2,
    };
    let core = Core::attach(rel, program, Arc::new(lowered), home, installed)?;
    Ok((core, report))
}

fn restore_error(error: worth_relational::Error, point: crate::RecoveryPoint) -> Error {
    let gesture = if let worth_relational::Error::GestureActive(branch) = error {
        Some(branch)
    } else if matches!(error, worth_relational::Error::SpeculativeBranches) {
        None
    } else {
        return Error::from(error);
    };
    Error::SpeculativeCut {
        point: Box::new(point),
        gesture,
    }
}
