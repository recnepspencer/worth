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

use std::any::TypeId;
use std::collections::BTreeSet;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use worth_authz::{GrantTarget, Rights};
use worth_home::{LaterAuthority, OpenReport};
use worth_id::HomeId;
use worth_query_decl::lowering::{HasResource, ProgramScope, ProjectResources};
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

type DeferredResource<P> = Box<
    dyn Fn(&Home<P>, &mut <P as ProgramScope>::ResourceSlots) -> Result<(), Error> + Send + Sync,
>;
type PartResourceHook<P> = Box<dyn FnOnce(&<P as ProgramScope>::Resources)>;

#[derive(Default)]
pub(super) struct Bindings {
    pub(super) settlement: SettlementBindings,
    pub(super) schedules: ScheduleRegistry,
    pub(super) installed: Installed,
}

/// Registrations lent to a domain crate by [`HomeBuilder::bind_part`]. The
/// part sees only declarations in its own scope, including its explicit uses.
pub struct PartBuilder<'a, M: ProgramScope> {
    bindings: &'a mut Bindings,
    resources: Arc<OnceLock<M::Resources>>,
    part_hooks: Vec<PartResourceHook<M>>,
    part: PhantomData<fn(M) -> M>,
}

impl<M: ProgramScope> PartBuilder<'_, M> {
    pub(super) fn bindings(&mut self) -> &mut Bindings {
        self.bindings
    }

    pub(super) fn resources_cell(&self) -> Arc<OnceLock<M::Resources>> {
        self.resources.clone()
    }

    pub(super) fn push_part_hook(&mut self, hook: PartResourceHook<M>) {
        self.part_hooks.push(hook);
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
/// and typed resources its program declares.
pub struct HomeBuilder<P: ProgramScope> {
    source: StoreSource,
    config: HomeConfig,
    bindings: Bindings,
    resources: Arc<OnceLock<P::Resources>>,
    resource_slots: P::ResourceSlots,
    provided_resources: BTreeSet<TypeId>,
    deferred_resources: Vec<DeferredResource<P>>,
    part_hooks: Vec<PartResourceHook<P>>,
    duplicate_resource: Option<&'static str>,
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
            resources: Arc::new(OnceLock::new()),
            resource_slots: P::ResourceSlots::default(),
            provided_resources: BTreeSet::new(),
            deferred_resources: Vec::new(),
            part_hooks: Vec::new(),
            duplicate_resource: None,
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

    /// Register a concrete typed resource `R` declared in `P`'s `resources: [...]`
    /// for actions using `with = R`. Opening refuses missing or duplicate resources.
    #[must_use]
    pub fn provide<R: Send + Sync + 'static>(mut self, resource: R) -> Self
    where
        P: HasResource<R>,
    {
        if !self.provided_resources.insert(TypeId::of::<R>()) {
            self.duplicate_resource
                .get_or_insert(std::any::type_name::<R>());
            return self;
        }
        P::set_resource(&mut self.resource_slots, Arc::new(resource));
        self
    }

    /// Register a typed resource `R` constructed from the newly opened `&Home<P>`
    /// (for example `JobDispatcher::open`) without creating a `Home` reference cycle.
    #[must_use]
    pub fn provide_from<R: Send + Sync + 'static>(
        mut self,
        open: impl Fn(&Home<P>) -> Result<R, Error> + Send + Sync + 'static,
    ) -> Self
    where
        P: HasResource<R>,
    {
        if !self.provided_resources.insert(TypeId::of::<R>()) {
            self.duplicate_resource
                .get_or_insert(std::any::type_name::<R>());
            return self;
        }
        self.deferred_resources.push(Box::new(move |home, slots| {
            let resource = open(home)?;
            P::set_resource(slots, Arc::new(resource));
            Ok(())
        }));
        self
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

    pub(super) fn resources_cell(&self) -> Arc<OnceLock<P::Resources>> {
        self.resources.clone()
    }

    pub(super) fn push_part_hook(&mut self, hook: PartResourceHook<P>) {
        self.part_hooks.push(hook);
    }

    /// Opens the home, recovering it if it was open before; refuses while
    /// a producer or typed `with` resource the program requires is not
    /// registered or a host-bound rule has no closure, before touching media.
    pub fn open(mut self) -> Result<(Home<P>, OpenReport), Error> {
        if self.recovery.is_some() {
            return Err(Error::unsupported(
                "recovery_source",
                "use an isolated open or restore",
            ));
        }
        if let Some(dup) = self.duplicate_resource {
            return Err(Error::unsupported(
                dup,
                "resource already provided; call `.provide` or `.provide_from` once per resource type",
            ));
        }
        for (tid, name) in P::required_resources() {
            if !self.provided_resources.contains(&tid) {
                return Err(Error::unsupported(
                    name,
                    "missing required resource; register it with HomeBuilder::provide or HomeBuilder::provide_from",
                ));
            }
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
        let home = <Home<P> as RuntimeHome<P>>::from_runtime(
            core,
            Arc::new(self.bindings.schedules),
            self.resources.clone(),
        );
        let base_slots = self.resource_slots;
        let deferred = self.deferred_resources;
        let rebuilder: Arc<dyn Fn(&Home<P>) -> Result<P::Resources, Error> + Send + Sync> =
            Arc::new(move |h: &Home<P>| {
                let mut slots = base_slots.clone();
                for hook in &deferred {
                    hook(h, &mut slots)?;
                }
                P::finalize_resources(slots).map_err(|name| {
                    Error::unsupported(
                        name,
                        "missing required resource; register it with HomeBuilder::provide or HomeBuilder::provide_from",
                    )
                })
            });
        <Home<P> as RuntimeHome<P>>::install_resource_rebuilder(&home, Arc::clone(&rebuilder));
        let finalized = rebuilder(&home)?;
        for hook in self.part_hooks {
            hook(&finalized);
        }
        self.resources.get_or_init(|| finalized);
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
    pub fn bind_part<M>(
        mut self,
        install: impl FnOnce(PartBuilder<'_, M>) -> PartBuilder<'_, M>,
    ) -> Self
    where
        P: worth_query_decl::lowering::Contains<M>,
        M: worth_query_decl::lowering::WorthPart + ProjectResources<P>,
    {
        let part_res = Arc::new(OnceLock::new());
        let builder = install(
            PartBuilder {
                bindings: self.bindings(),
                resources: part_res.clone(),
                part_hooks: Vec::new(),
                part: PhantomData,
            }
            .register_derived(),
        );
        let nested_hooks = builder.part_hooks;
        self.push_part_hook(Box::new(move |parent_res: &P::Resources| {
            let projected = M::project_resources(parent_res);
            for hook in nested_hooks {
                hook(&projected);
            }
            part_res.get_or_init(|| projected);
        }));
        self
    }
}
