//! Recovery doors: restoring an immutable child from a verified archive,
//! and reopening one, with the same implementations an open lowers with.

use std::sync::Arc;

use worth_home::{LaterAuthority, Restored};
use worth_id::HomeId;
use worth_query_decl::{ProgramDecl, WorthProgram};
use worth_query_host::{Error, Home};
use worth_query_runtime::{
    backup_release, error_from_inner, Core, ErrorInner, HomeConfig, Installed, RuntimeHome,
    VerifiedBase, VerifiedPrefix,
};
use worth_query_settle::Lowered;
use worth_store::{DirectoryMode, RecoveryPoint, StoreSource};

use super::HomeBuilder;
use crate::isolated::{IsolatedHome, RestoreReport};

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
        let rel = worth_home::Home::open_read_only(path, lowered.schema().clone(), config)?;
        let core = Core::attach(
            rel,
            program,
            Arc::new(lowered),
            self.config,
            self.bindings.installed,
            <Home<P> as RuntimeHome<P>>::family_inspector(),
        )?;
        Ok(IsolatedHome::new(core))
    }

    fn archived(&mut self) -> Result<(ProgramDecl, Lowered, worth_home::HomeConfig), Error> {
        let (program, lowered) = Core::lower::<P>(
            &self.config,
            &self.bindings.settlement,
            Some(&mut self.bindings.installed),
        )?;
        let config = self
            .config
            .relational()
            .archive_program(program.name(), program.version());
        Ok((program, lowered, config))
    }

    fn snapshot_path(&self) -> Result<&std::path::Path, Error> {
        let refused = |reason| Err(Error::unsupported("open_read_only", reason));
        if !matches!(self.owner, Ok(None)) || self.recovery.is_some() {
            return refused("requires an existing standalone home");
        }
        let StoreSource::Directory(path, DirectoryMode::ExistingOnly) = &self.source else {
            return refused("requires an existing directory");
        };
        Ok(path)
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
        let (core, report) = restore::<P>(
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
        let rel = worth_home::Home::open_isolated(
            self.source,
            lowered.schema().clone(),
            config,
            identity,
        )?;
        let core = Core::attach(
            rel,
            program,
            Arc::new(lowered),
            self.config,
            self.bindings.installed,
            <Home<P> as RuntimeHome<P>>::family_inspector(),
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
        let options = self.recovery.ok_or_else(|| {
            Error::unsupported("recovery_source", "supply the parent Home and deployment")
        })?;
        let (program, lowered, config) = self.archived()?;
        let release = backup_release(&program, options.deployment);
        Ok(RecoveryProgram {
            program,
            lowered,
            config,
            identity: (options.parent, options.deployment, release),
        })
    }
}

fn restore<P: WorthProgram>(
    destination: StoreSource,
    home: HomeConfig,
    recovery: RecoveryProgram,
    installed: Installed,
    (source, later): (VerifiedPrefix<'_>, LaterAuthority),
) -> Result<(Arc<Core>, RestoreReport), Error> {
    let RecoveryProgram {
        program,
        lowered,
        config,
        identity,
    } = recovery;
    let (chain, point, limits) = worth_query_runtime::verified_prefix_parts(&source);
    let restored = worth_home::Home::restore(
        destination,
        lowered.schema().clone(),
        config,
        identity,
        (chain, point, limits),
        later,
    )
    .map_err(|error| restore_error(error, point))?;
    let (rel, prefix) = match restored {
        Restored::Child(child, prefix) => (*child, prefix),
        Restored::RevokedLater(found) => {
            return Err(error_from_inner(ErrorInner::RevokedLater(found)));
        }
    };
    let report = RestoreReport {
        prefix,
        destination: worth_query_runtime::config_engine(&home).id(),
        destination_epoch: rel.epoch().get(),
        release: identity.2,
    };
    let core = Core::attach(
        rel,
        program,
        Arc::new(lowered),
        home,
        installed,
        <Home<P> as RuntimeHome<P>>::family_inspector(),
    )?;
    Ok((core, report))
}

fn restore_error(error: worth_relational::Error, point: RecoveryPoint) -> Error {
    let gesture = if let worth_relational::Error::GestureActive(branch) = error {
        Some(branch)
    } else if matches!(error, worth_relational::Error::SpeculativeBranches) {
        None
    } else {
        return Error::from(error);
    };
    error_from_inner(ErrorInner::SpeculativeCut {
        point: Box::new(point),
        gesture,
    })
}
