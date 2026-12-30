//! Opening a home with the implementations its program's declarations
//! need: every tier-one producer the program requires, and what each
//! declared action does when a schedule fires it. A home missing a
//! required producer refuses to open, as does one missing the closure of
//! a rule its program declares host-bound.
mod footprint;
mod recovery;
mod rules;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::Arc;

use worth_authz::{GrantTarget, Rights};
use worth_home::Occurrence;
use worth_home::{LaterAuthority, OpenReport};
use worth_query_decl::{
    Action, Declares, DetailOf, EndRef, Entity, EntityRef, NoDetail, OpenOf, PairProducer,
    Producer, ProgramDecl, Settled, WorthAction, WorthEntity, WorthPairProducer, WorthProducer,
    WorthProgram, WorthSettledRow,
};
use worth_relational::{InitialOwner, Unproduced};
use worth_store::{DirectoryMode, Media, StoreSource};

use crate::config::HomeConfig;
use crate::home::{backup, Home, ScheduleRegistry};
use crate::produce::{DetailReads, PairReads, ProducerReads, ProducerRegistry, Production};
use crate::rules::RuleRegistry;
use crate::write::Draft;
use crate::{Error, HomeId};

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

    /// Inspect the durable snapshot of an existing directory. Programs
    /// with required producers use [`HomeBuilder::open_read_only`].
    pub fn open_read_only(
        path: impl Into<PathBuf>,
        config: HomeConfig,
    ) -> Result<crate::IsolatedHome<P>, Error> {
        Self::directory(path, DirectoryMode::ExistingOnly, config).open_read_only()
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
    rules: RuleRegistry,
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
        crate::InstalledRelease::new(&self.config, self.bound(), deployment)
    }

    fn new(source: StoreSource, config: HomeConfig) -> Self {
        Self {
            source,
            config,
            producers: ProducerRegistry::default(),
            rules: RuleRegistry::default(),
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

    /// Settle one row per reached path. Returning None prunes the subtree.
    #[must_use]
    pub fn produce_paths<W>(
        mut self,
        decide: impl Fn(
                &mut crate::PathReads<'_, W>,
                crate::PathStep<'_, W>,
            ) -> Result<Option<crate::Reached<W>>, Unproduced>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: worth_query_decl::WorthPathProducer<
            Row: worth_query_decl::WorthSettledRow<Detail = worth_query_decl::NoDetail>,
        >,
        P: Declares<worth_query_decl::PathProducer, W>
            + Declares<worth_query_decl::Settled, W::Row>
            + Declares<Entity, W::Step>,
    {
        self.producers.paths::<W>(decide);
        self
    }

    /// Settles one row per pair whose index entries meet; `None` stores no
    /// row. `decide` sees one pair and learns of no other: a total over
    /// pairs is a reading, never a settled row.
    #[must_use]
    pub fn produce_pairs<W>(
        mut self,
        decide: impl Fn(
                &mut PairReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: WorthPairProducer<Row: WorthSettledRow<Detail = NoDetail>>,
        P: Declares<PairProducer, W> + Declares<Settled, W::Row>,
    {
        self.producers.pairs::<W>(decide, |_, _| {
            Err(Unproduced::refused("the row has no restricted payload"))
        });
        self
    }

    /// The same, plus one restricted payload `detail` computes from inputs of
    /// the payload's own policy. Its refusal is stored inside the payload, so
    /// a reader without that right cannot tell it ran.
    #[must_use]
    pub fn produce_pairs_with_detail<W>(
        mut self,
        decide: impl Fn(
                &mut PairReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced>
            + Send
            + Sync
            + 'static,
        detail: impl Fn(&mut DetailReads<'_, W>, &OpenOf<W::Row>) -> Result<DetailOf<W::Row>, Unproduced>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: WorthPairProducer,
        P: Declares<PairProducer, W> + Declares<Settled, W::Row>,
    {
        self.producers.pairs::<W>(decide, detail);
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
        P: Declares<Producer, W> + Declares<Entity, E>,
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
        P: Declares<Producer, W> + Declares<Entity, E>,
    {
        self.producers
            .register_rows::<W, E>(Production::Rows, produce);
        self
    }

    /// Register a keyed writer that runs after every rank has settled.
    /// [`ProducerReads::departing`] supplies only this writer and subject's
    /// committed slots, independently of the current stage order.
    /// Unlike [`Self::produce_rows`], it sees the entire rank range within
    /// its disclosure partition. It may also read the rows, links and
    /// outputs of strictly earlier terminal stages. A read of its own stage
    /// or a later one refuses the commit, even if the callback catches it.
    ///
    /// Reading a table emitted by another terminal writer orders this writer
    /// after it. Use `after(Other)` for dependencies without a table read.
    /// Its subject is an authored row, or one emitted by a ranked writer or
    /// an earlier terminal stage. Opening refuses any other order. Scalar
    /// reductions may read the rows of every stage.
    #[must_use]
    pub fn produce_terminal_rows<W, E>(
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
        P: Declares<Producer, W> + Declares<Entity, E>,
    {
        self.producers
            .register_rows::<W, E>(Production::TerminalRows, produce);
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
        P: Declares<Action, A> + 'static,
    {
        self.schedules.register::<P, A>(handler);
        self
    }

    /// Opens the home, recovering it if it was open before; refuses while
    /// a producer the program requires is not registered or a host-bound
    /// rule has no closure, before touching media, or when a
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
            (&self.producers, &self.rules),
            self.schedules,
            self.owner?,
        )
    }

    /// The implementations every door lowers the program with.
    fn bound(&self) -> (&ProducerRegistry, &RuleRegistry) {
        (&self.producers, &self.rules)
    }
}

impl<P: WorthProgram> HomeBuilder<P> {
    /// Enroll blank media or recover its existing import-only role.
    pub fn open_replica(self, site: crate::ReplicaSite) -> Result<crate::ReadReplica<P>, Error> {
        if self.owner?.is_some() || self.recovery.is_some() || !self.schedules.handlers.is_empty() {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        let program = ProgramDecl::of::<P>()?;
        let lowered = backup::lower(
            &program,
            &P::authorization(),
            &self.config,
            (&self.producers, &self.rules),
        )?;
        let config = self
            .config
            .relational()
            .archive_program(program.name(), program.version());
        crate::ReadReplica::open(
            self.source,
            config,
            self.config.engine.id(),
            &program,
            lowered,
            site,
        )
    }
}
