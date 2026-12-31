//! Opening a home with the implementations its program's declarations
//! need: every tier-one producer the program requires, and what each
//! declared action does when a schedule fires it. A home missing a
//! required producer refuses to open, as does one missing the closure of
//! a rule its program declares host-bound.

// Both fluent surfaces register into the very same registries. Only the
// owning builder can change the source, policy or lifecycle of a home.
macro_rules! registrations {
    ($($method:item)*) => {
        impl<P: worth_query_decl::WorthProgram> $crate::builder::HomeBuilder<P> {
            $($method)*
        }
        impl<P: worth_query_decl::lowering::WorthPart> $crate::builder::PartBuilder<'_, P> {
            $($method)*
        }
    };
}

mod auto_install;
mod footprint;
mod recovery;
mod rules;
pub use auto_install::{AutoInstall, InstallEntries, InstallParts};
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::Arc;

use worth_authz::{GrantTarget, Rights};
use worth_home::Occurrence;
use worth_home::{LaterAuthority, OpenReport};
use worth_query_decl::lowering::{
    Action, Approves, Declares, Entity, NoDetail, PairProducer, Producer, Settled, WorthAction,
    WorthApprovalCase, WorthPairProducer, WorthSettledRow, WorthSubject,
};
use worth_query_decl::{
    lowering::DetailOf, lowering::DetailRefusalOf, lowering::EndRef, lowering::OpenOf, WorthProgram,
};
use worth_relational::InitialOwner;
use worth_store::{DirectoryMode, Media, StoreSource};

use crate::config::HomeConfig;
use crate::home::{Home, ScheduleRegistry};
use crate::write::Draft;
use crate::{Error, HomeId};
use worth_query_settle::{ProducerReads, ProducerStop, SettlementBindings, Unproduced};

impl<P: WorthProgram> Home<P> {
    /// Opens the home on `media`, recovering it if it was open before. The
    /// program is assembled and checked, and every read and write is
    /// authorized by its declared authorization with every
    /// conflict-of-interest rule its relations declare
    /// ([`ProgramDecl::governed`](worth_query_decl::ProgramDecl::governed));
    /// there is no ungoverned door. A program declaring required producers
    /// opens through [`Home::builder`], which is given their
    /// implementations.
    #[inline]
    pub fn open(
        media: impl Media + 'static,
        config: HomeConfig,
    ) -> Result<(Self, OpenReport), Error>
    where
        P::Parts: InstallParts<P>,
    {
        Self::builder(media, config).open()
    }

    /// A home on `media`, opened once it is given the implementations its
    /// program declares.
    #[inline]
    pub fn builder(media: impl Media + 'static, config: HomeConfig) -> HomeBuilder<P>
    where
        P::Parts: InstallParts<P>,
    {
        HomeBuilder::new(StoreSource::Shared(Arc::new(media)), config)
    }

    /// A directory builder for separate New and Open commands. Nothing
    /// touches the path until [`HomeBuilder::open`] admits the program.
    /// [`HomeBuilder::initial_owner`] can enroll a creator atomically.
    /// [`DirectoryMode::ExistingOnly`] never initializes missing or empty media.
    ///
    /// ```no_run
    /// use worth_query_decl::WorthProgram;
    /// use worth_query_host::{DirectoryMode::ExistingOnly, Home, HomeConfig, InstallParts};
    /// fn reopen<P: WorthProgram>(path: &std::path::Path, config: HomeConfig)
    /// where
    ///     P::Parts: InstallParts<P>,
    /// {
    ///     let _opened = Home::<P>::directory(path, ExistingOnly, config).open();
    /// }
    /// ```
    #[inline]
    pub fn directory(
        path: impl Into<PathBuf>,
        mode: DirectoryMode,
        config: HomeConfig,
    ) -> HomeBuilder<P>
    where
        P::Parts: InstallParts<P>,
    {
        HomeBuilder::new(StoreSource::Directory(path.into(), mode), config)
    }
}

#[derive(Default)]
struct Bindings {
    settlement: SettlementBindings,
    schedules: ScheduleRegistry,
    installed: crate::home::Installed,
}

/// Registrations lent to a domain crate by [`HomeBuilder::part`]. The part
/// sees only declarations in its own scope, including its explicit uses.
pub struct PartBuilder<'a, M> {
    bindings: &'a mut Bindings,
    part: PhantomData<fn(M) -> M>,
}

impl<M> PartBuilder<'_, M> {
    fn bindings(&mut self) -> &mut Bindings {
        self.bindings
    }
}

/// A home of program `P` not opened yet, gathering the implementations
/// its program declares.
pub struct HomeBuilder<P> {
    source: StoreSource,
    config: HomeConfig,
    bindings: Bindings,
    owner: Result<Option<InitialOwner>, Error>,
    recovery: Option<(HomeId, [u8; 32])>,
    later: LaterAuthority,
    program: PhantomData<fn(P) -> P>,
}

impl<P: WorthProgram> HomeBuilder<P> {
    pub fn installed_release(
        &self,
        deployment: [u8; 32],
    ) -> Result<crate::InstalledRelease<P>, Error> {
        crate::InstalledRelease::new(&self.config, &self.bindings.settlement, deployment)
    }

    fn new(source: StoreSource, config: HomeConfig) -> Self
    where
        P::Parts: InstallParts<P>,
    {
        let builder = Self {
            source,
            config,
            bindings: Bindings::default(),
            owner: Ok(None),
            recovery: None,
            later: LaterAuthority::default(),
            program: PhantomData,
        }
        .register_derived();
        P::Parts::install_parts(builder)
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

    fn bindings(&mut self) -> &mut Bindings {
        &mut self.bindings
    }

    /// Register a domain's implementations without requiring it to name
    /// this program. The callback borrows only this home's registries.
    #[must_use]
    #[inline]
    pub fn part<M: worth_query_decl::lowering::WorthPart>(
        mut self,
        bind: impl FnOnce(PartBuilder<'_, M>) -> PartBuilder<'_, M>,
    ) -> Self
    where
        P: worth_query_decl::lowering::Contains<M>,
    {
        bind(
            PartBuilder {
                bindings: &mut self.bindings,
                part: PhantomData,
            }
            .register_derived(),
        );
        self
    }
}

mod registrations;

impl<P: WorthProgram> HomeBuilder<P> {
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
        self.bindings.schedules.admit()?;
        Home::open_with(
            self.source,
            self.config,
            &self.bindings.settlement,
            (self.bindings.schedules, self.bindings.installed),
            self.owner?,
        )
    }
}

impl<P: WorthProgram> HomeBuilder<P> {
    /// Enroll blank media or recover its existing import-only role.
    pub fn open_replica(self, site: crate::ReplicaSite) -> Result<crate::ReadReplica<P>, Error> {
        if self.owner?.is_some()
            || self.recovery.is_some()
            || !self.bindings.schedules.handlers.is_empty()
        {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        let (program, lowered) = self.config.lower::<P>(&self.bindings.settlement, None)?;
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

registrations! {
    /// Installs the one implementation of question `W`, reading only through
    /// the [`Confined`](crate::Confined) it is handed. An answer is reused
    /// until something it read, or the answer to a question it asked, moves.
    /// Change `W`'s version when the meaning of its answer changes. Opening
    /// refuses a declared question without an implementation, or with two,
    /// with [`Error::RecipeBinding`].
    #[must_use]
    pub fn recipe<W: worth_query_decl::lowering::WorthRecipe>(
        mut self,
        answer: impl Fn(&crate::Confined<'_, P, W>, &W::Question) -> Result<W::Output, crate::Demanded<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        P: Declares<Producer, W> + 'static,
    {
        let recipe = crate::read::installed::<P, W>(answer);
        self.bindings().installed.recipes.install(recipe);
        self
    }
}
