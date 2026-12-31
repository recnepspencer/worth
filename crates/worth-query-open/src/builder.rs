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
mod pair;
mod recovery;
mod registrations;
mod rules;

use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::Arc;

use worth_authz::{GrantTarget, Rights};
use worth_home::{LaterAuthority, OpenReport};
use worth_id::HomeId;
use worth_query_decl::WorthProgram;
use worth_query_host::{Error, Home};
use worth_query_runtime::{
    Core, HomeConfig, Installed, InstalledRelease, ReadReplica, ReplicaSite, RuntimeHome,
    ScheduleRegistry,
};
use worth_query_settle::SettlementBindings;
use worth_relational::InitialOwner;
use worth_store::{DirectoryMode, Media, StoreSource};

pub use auto_install::{AutoInstall, InstallEntries, InstallParts};
pub use pair::PairDetail;

#[derive(Default)]
pub(super) struct Bindings {
    pub(super) settlement: SettlementBindings,
    pub(super) schedules: ScheduleRegistry,
    pub(super) installed: Installed,
}

/// Registrations lent to a domain crate by [`HomeBuilder::bind_part`]. The
/// part sees only declarations in its own scope, including its explicit uses.
pub struct PartBuilder<'a, M> {
    bindings: &'a mut Bindings,
    part: PhantomData<fn(M) -> M>,
}

impl<M> PartBuilder<'_, M> {
    pub(super) fn bindings(&mut self) -> &mut Bindings {
        self.bindings
    }
}

/// Expected archive identity, supplied independently of the archive bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryOptions {
    pub(super) parent: HomeId,
    pub(super) deployment: [u8; 32],
}

impl RecoveryOptions {
    pub fn new(parent: HomeId, deployment: [u8; 32]) -> Self {
        Self { parent, deployment }
    }
}

/// A home of program `P` not opened yet, gathering the implementations
/// its program declares.
pub struct HomeBuilder<P> {
    source: StoreSource,
    config: HomeConfig,
    bindings: Bindings,
    owner: Result<Option<InitialOwner>, Error>,
    recovery: Option<RecoveryOptions>,
    later: LaterAuthority,
    program: PhantomData<fn(P) -> P>,
}

impl<P: WorthProgram> HomeBuilder<P> {
    /// No media is opened while collecting implementations.
    pub fn new(source: impl Into<StoreSource>, config: HomeConfig) -> Self
    where
        P::Parts: InstallParts<P>,
    {
        let builder = Self {
            source: source.into(),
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

    /// Convenience constructor for an already-boxed or concrete `Media`.
    pub fn media(media: impl Media + 'static, config: HomeConfig) -> Self
    where
        P::Parts: InstallParts<P>,
    {
        Self::new(StoreSource::Shared(Arc::new(media)), config)
    }

    /// Convenience constructor for a directory with an explicit `DirectoryMode`.
    pub fn directory(path: impl Into<PathBuf>, mode: DirectoryMode, config: HomeConfig) -> Self
    where
        P::Parts: InstallParts<P>,
    {
        Self::new(StoreSource::Directory(path.into(), mode), config)
    }

    pub fn installed_release(&self, deployment: [u8; 32]) -> Result<InstalledRelease<P>, Error> {
        InstalledRelease::new(&self.config, &self.bindings.settlement, deployment)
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

    /// Bind the expected parent and deployment independently of the archive.
    /// The builder's `HomeConfig` identifies a distinct child.
    #[must_use]
    pub fn recovery_source(mut self, options: RecoveryOptions) -> Self {
        self.recovery = Some(options);
        self
    }

    /// Decides what a restore does when the archive withdraws access after
    /// its point, which would otherwise return: undecided, it refuses with
    /// [`OpenErrorExt::revoked_later`](crate::OpenErrorExt::revoked_later)
    /// and publishes nothing.
    #[must_use]
    pub fn later_authority(mut self, decision: LaterAuthority) -> Self {
        self.later = decision;
        self
    }

    pub(super) fn bindings(&mut self) -> &mut Bindings {
        &mut self.bindings
    }

    /// Opens the home, recovering it if it was open before; refuses while
    /// a producer the program requires is not registered or a host-bound
    /// rule has no closure, before touching media, or when a
    /// schedule handler is registered for an action that requires an
    /// ability or a step-up.
    pub fn open(mut self) -> Result<(Home<P>, OpenReport), Error> {
        if self.recovery.is_some() {
            return Err(Error::unsupported(
                "recovery_source",
                "use an isolated open or restore",
            ));
        }
        self.bindings.schedules.admit()?;
        let prepared = Core::lower::<P>(
            &self.config,
            &self.bindings.settlement,
            Some(&mut self.bindings.installed),
        )?;
        let (core, report) = Core::open(
            self.source,
            prepared,
            self.config,
            self.bindings.installed,
            self.owner?,
            <Home<P> as RuntimeHome<P>>::family_inspector(),
        )?;
        let home =
            <Home<P> as RuntimeHome<P>>::from_runtime(core, Arc::new(self.bindings.schedules));
        Ok((home, report))
    }

    /// Enroll blank media or recover its existing import-only role.
    pub fn open_replica(self, site: ReplicaSite) -> Result<ReadReplica<P>, Error> {
        if self.owner?.is_some()
            || self.recovery.is_some()
            || !self.bindings.schedules.handlers.is_empty()
        {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        let (program, lowered) = Core::lower::<P>(&self.config, &self.bindings.settlement, None)?;
        let config = self
            .config
            .relational()
            .archive_program(program.name(), program.version());
        ReadReplica::open(
            self.source,
            config,
            worth_query_runtime::config_engine(&self.config).id(),
            &program,
            lowered,
            site,
        )
    }
}

registrations! {
    /// Register a domain's implementations without requiring it to name
    /// this program. The callback borrows only this home's registries.
    #[must_use]
    pub fn bind_part<M: worth_query_decl::lowering::WorthPart>(
        mut self,
        install: impl FnOnce(PartBuilder<'_, M>) -> PartBuilder<'_, M>,
    ) -> Self
    where
        P: worth_query_decl::lowering::Contains<M>,
    {
        install(
            PartBuilder {
                bindings: self.bindings(),
                part: PhantomData,
            }
            .register_derived(),
        );
        self
    }
}
