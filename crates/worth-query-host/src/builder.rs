//! Opening a home with the implementations its program's declarations
//! need: every tier-one producer the program requires, and what each
//! declared action does when a schedule fires it. A home missing a
//! required producer refuses to open.
mod footprint;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::Arc;

use worth_authz::{GrantTarget, Rights};
use worth_home::Occurrence;
use worth_home::{LaterAuthority, OpenReport, Restored};
use worth_query_decl::{
    Declares, EntityRef, WorthAction, WorthEntity, WorthProducer, WorthProgram,
};
use worth_relational::{InitialOwner, Unproduced};
use worth_store::{DirectoryMode, Media, StoreSource};

use crate::config::HomeConfig;
use crate::home::{backup, Core, Home, ScheduleRegistry};
use crate::produce::{ProducerReads, ProducerRegistry, Production};
use crate::write::Draft;
use crate::Error;
use crate::{HomeId, IsolatedHome, RestoreReport, VerifiedBase, VerifiedPrefix};

impl<P: WorthProgram> Home<P> {
    /// Opens the home on `media`, recovering it if it was open before. The
    /// program is assembled and checked, and every read and write is
    /// authorized by its declared authorization with every
    /// conflict-of-interest rule its relations declare
    /// ([`ProgramDecl::governed`](worth_query_decl::ProgramDecl::governed));
    /// there is no ungoverned door. A program declaring required producers
    /// opens through [`Home::builder`], which is given their
    /// implementations.
    pub fn open(
        media: impl Media + 'static,
        config: HomeConfig,
    ) -> Result<(Self, OpenReport), Error> {
        Self::builder(media, config).open()
    }

    /// A home on `media`, opened once it is given the implementations its
    /// program declares.
    pub fn builder(media: impl Media + 'static, config: HomeConfig) -> HomeBuilder<P> {
        HomeBuilder::new(StoreSource::Shared(Arc::new(media)), config)
    }

    /// A directory builder for separate New and Open commands. Nothing
    /// touches the path until [`HomeBuilder::open`] admits the program.
    /// [`HomeBuilder::initial_owner`] can enroll a creator atomically.
    /// [`DirectoryMode::ExistingOnly`] never initializes missing or empty media.
    ///
    /// ```no_run
    /// use worth_query_decl::WorthProgram;
    /// use worth_query_host::{DirectoryMode::ExistingOnly, Home, HomeConfig};
    /// fn reopen<P: WorthProgram>(path: &std::path::Path, config: HomeConfig) {
    ///     let _opened = Home::<P>::directory(path, ExistingOnly, config).open();
    /// }
    /// ```
    pub fn directory(
        path: impl Into<PathBuf>,
        mode: DirectoryMode,
        config: HomeConfig,
    ) -> HomeBuilder<P> {
        HomeBuilder::new(StoreSource::Directory(path.into(), mode), config)
    }
}

/// A home of program `P` not opened yet, gathering the implementations
/// its program declares.
pub struct HomeBuilder<P> {
    source: StoreSource,
    config: HomeConfig,
    producers: ProducerRegistry,
    schedules: ScheduleRegistry,
    owner: Result<Option<InitialOwner>, Error>,
    recovery: Option<(HomeId, [u8; 32])>,
    later: LaterAuthority,
    program: PhantomData<fn() -> P>,
}

impl<P: WorthProgram> HomeBuilder<P> {
    pub fn installed_release(
        &self,
        deployment: [u8; 32],
    ) -> Result<crate::InstalledRelease<P>, Error> {
        crate::InstalledRelease::new(&self.config, &self.producers, deployment)
    }

    fn new(source: StoreSource, config: HomeConfig) -> Self {
        Self {
            source,
            config,
            producers: ProducerRegistry::default(),
            schedules: ScheduleRegistry::default(),
            owner: Ok(None),
            recovery: None,
            later: LaterAuthority::default(),
            program: PhantomData,
        }
    }

    /// Enrolls one active principal with exactly these root allows in the
    /// first durable incarnation. Only [`DirectoryMode::CreateOnly`] accepts
    /// this option. [`Self::open`] refuses repeated calls, an empty key or
    /// grant list, duplicate targets or empty rights before touching the path.
    #[must_use]
    pub fn initial_owner(
        mut self,
        key: &[u8],
        grants: impl IntoIterator<Item = (GrantTarget, Rights)>,
    ) -> Self {
        self.owner = match self.owner {
            Ok(None) => Ok(Some(InitialOwner {
                key: key.to_vec(),
                grants: grants.into_iter().collect(),
            })),
            Ok(Some(_)) | Err(_) => Err(Error::unsupported(
                "initial_owner",
                "only one initial owner is allowed",
            )),
        };
        self
    }

    /// Registers `produce` as required producer `W`, settled over every
    /// row of `E` inside each commit that changes what it reads. Its
    /// refusal refuses that commit.
    #[must_use]
    pub fn produce<W, E>(
        mut self,
        produce: impl Fn(&mut ProducerReads<'_, '_, '_>, EntityRef<E>) -> Result<W::Output, Unproduced>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: WorthProducer,
        E: WorthEntity,
        P: Declares<W> + Declares<E>,
    {
        self.producers.register::<W, E>(produce);
        self
    }

    /// Registers a required producer returning both a scalar and the complete
    /// keyed set of its declared tables for each subject.
    #[must_use]
    pub fn produce_rows<W, E>(
        mut self,
        produce: impl Fn(
                &mut ProducerReads<'_, '_, '_>,
                EntityRef<E>,
                &mut crate::RowSet<W>,
            ) -> Result<W::Output, Unproduced>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: WorthProducer,
        E: WorthEntity,
        P: Declares<W> + Declares<E>,
    {
        self.producers
            .register_rows::<W, E>(Production::Rows, produce);
        self
    }

    /// Register a keyed writer that runs after every rank has settled.
    /// Unlike [`Self::produce_rows`], it sees the entire rank range within
    /// its disclosure partition. It may also read the rows, links and
    /// outputs of strictly earlier terminal stages. A read of its own stage
    /// or a later one refuses the commit, even if the callback catches it.
    ///
    /// Its subject is an authored row, or one emitted by a ranked writer or
    /// an earlier terminal stage. Opening refuses any other order. Scalar
    /// reductions may read the rows of every stage.
    #[must_use]
    pub fn produce_terminal_rows<W, E>(
        mut self,
        stage: u16,
        produce: impl Fn(
                &mut ProducerReads<'_, '_, '_>,
                EntityRef<E>,
                &mut crate::RowSet<W>,
            ) -> Result<W::Output, Unproduced>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: WorthProducer,
        E: WorthEntity,
        P: Declares<W> + Declares<E>,
    {
        self.producers
            .register_rows::<W, E>(Production::TerminalRows(stage), produce);
        self
    }

    /// Registers `handler` as what declared action `A` does each time a
    /// schedule defined with [`Draft::schedule`] fires it: one commit, as
    /// the principal that defined the schedule, writing only the rows `A`
    /// declares.
    #[must_use]
    pub fn on_schedule<A>(
        mut self,
        handler: impl Fn(&mut Draft<'_, P, A>, &Occurrence) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Self
    where
        A: WorthAction,
        P: Declares<A> + 'static,
    {
        self.schedules.register::<P, A>(handler);
        self
    }

    /// Opens the home, recovering it if it was open before; refuses while
    /// a producer the program requires is not registered, or when a
    /// schedule handler is registered for an action that requires an
    /// ability or a step-up.
    pub fn open(self) -> Result<(Home<P>, OpenReport), Error> {
        if self.recovery.is_some() {
            return Err(Error::unsupported(
                "recovery_source",
                "use an isolated open or restore",
            ));
        }
        self.schedules.admit()?;
        Home::open_with(
            self.source,
            self.config,
            &self.producers,
            self.schedules,
            self.owner?,
        )
    }
}

struct RecoveryProgram {
    program: worth_query_decl::ProgramDecl,
    lowered: crate::schema::Lowered,
    config: worth_home::HomeConfig,
    identity: (HomeId, [u8; 32], [u8; 32]),
}

impl<P: WorthProgram> HomeBuilder<P> {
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
        self,
        source: VerifiedPrefix<'_>,
    ) -> Result<(IsolatedHome<P>, RestoreReport), Error> {
        let program = self.isolated_program()?;
        let (core, report) = restore(self.source, self.config, program, (source, self.later))?;
        Ok((IsolatedHome::new(core), report))
    }

    /// Reopen an immutable child without its parent or archive.
    pub fn open_isolated(self) -> Result<IsolatedHome<P>, Error> {
        let RecoveryProgram {
            program,
            lowered,
            config,
            identity,
        } = self.isolated_program()?;
        let rel =
            worth_home::Home::open_isolated(self.source, lowered.schema.clone(), config, identity)?;
        Ok(IsolatedHome::new(Core::attach(
            rel,
            program,
            Arc::new(lowered),
            self.config,
        )?))
    }

    fn isolated_program(&self) -> Result<RecoveryProgram, Error> {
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
        let program = P::declaration()?;
        let lowered = backup::lower(&program, &P::authorization(), &self.config, &self.producers)?;
        let config = self
            .config
            .relational()
            .archive_program(program.name(), program.version());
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
        destination: home.home,
        destination_epoch: rel.epoch().get(),
        release: identity.2,
    };
    let core = Core::attach(rel, program, Arc::new(lowered), home)?;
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

impl<P: WorthProgram> HomeBuilder<P> {
    /// Enroll blank media or recover its existing import-only role.
    pub fn open_replica(self, site: crate::ReplicaSite) -> Result<crate::ReadReplica<P>, Error> {
        if self.owner?.is_some() || self.recovery.is_some() || !self.schedules.handlers.is_empty() {
            return Err(Error::ReplicaRole);
        }
        let program = P::declaration()?;
        let lowered = backup::lower(&program, &P::authorization(), &self.config, &self.producers)?;
        let config = self
            .config
            .relational()
            .archive_program(program.name(), program.version());
        crate::ReadReplica::open(
            self.source,
            config,
            self.config.home,
            &program,
            lowered,
            site,
        )
    }
}
