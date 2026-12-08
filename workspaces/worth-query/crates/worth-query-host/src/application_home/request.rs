//! Complete declaration and trusted service inputs for one Host opening.
use worth_query_declaration::facade::{
    application_program::{ApplicationProgramDefinition, ValidatedApplicationProgram},
    application_schema::{ApplicationSchemaComposition, ApplicationSchemaDeclaration},
};
use worth_query_execution::facade::{
    application_contribution::{
        WorthQueryApplicationContributionTuple, WorthQueryBootstrapAdvancementPhase,
    },
    application_installation::{WorthQueryApplicationLimits, WorthQueryApplicationProgramRoster},
    primary_graph::{WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial},
};
use worth_query_installation::facade::WorthQueryInstalledApplicationSchema;

pub enum WorthQueryApplicationHomeLocation {
    MemoryOnly,
    Directory(std::path::PathBuf),
}

pub struct WorthQueryApplicationHomeRequest<
    'authoring,
    Schema,
    Program,
    Transition = super::transition::NoHomeProgramTransition,
> where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    pub(super) transition: Transition,
    pub(super) location: WorthQueryApplicationHomeLocation,
    pub(super) program: ValidatedApplicationProgram<Schema, Program>,
    pub(super) roster: WorthQueryApplicationProgramRoster<'authoring, Schema>,
    pub(super) declaration: ApplicationSchemaDeclaration<Schema>,
    pub(super) configuration:
        <Program::Contributions as WorthQueryApplicationContributionTuple<Schema>>::Configuration,
    pub(super) build: worth_foundational::facade::ApplicationBuildIdentity,
    pub(super) limits: WorthQueryApplicationLimits,
    pub(super) checkpoint_limits: worth_store_application::ApplicationHomeCheckpointLimits,
    pub(super) commit_durability: worth_store_application::StoreCommitDurability,
    pub(super) storage_budget: worth_store_application::StorageBudgetEnvelope,
    pub(super) wal_group_commit_policy: worth_store_application::WalGroupCommitPolicy,
    pub(super) opening_control:
        Option<worth_store_application::ApplicationHomeOpeningControlForTest>,
    pub(super) authorization_time_source:
        Option<worth_query_execution::facade::primary_graph::WorthQueryRuntimeClock>,
    pub(super) branch_authorization: super::runtime::InstalledBranchAuthorization<Schema>,
    pub(super) fork_authorization: super::runtime::InstalledForkAuthorization<Schema>,
    pub(super) kms_provider: super::secret_custody::HomeKeyProvider,
    pub(super) external_effect_transport: Option<
        std::sync::Arc<
            dyn worth_query_execution::facade::primary_graph::WorthQueryExternalEffectTransport,
        >,
    >,
    pub(super) initial_state: Box<
        dyn FnOnce(
                &WorthQueryBootstrapAdvancementPhase<'_>,
                &mut WorthQueryPrimaryGraphBootstrap<Schema>,
                &WorthQueryInstalledApplicationSchema<Schema>,
            ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
            + 'authoring,
    >,
    pub(super) global_initial_state:
        Option<super::home_config::GlobalInitialStateFn<'authoring, Schema>>,
}
impl<'authoring, Schema, Program> WorthQueryApplicationHomeRequest<'authoring, Schema, Program>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    pub fn new(
        location: WorthQueryApplicationHomeLocation,
        program: ValidatedApplicationProgram<Schema, Program>,
        roster: WorthQueryApplicationProgramRoster<'authoring, Schema>,
        declaration: ApplicationSchemaDeclaration<Schema>,
        configuration: <Program::Contributions as WorthQueryApplicationContributionTuple<Schema>>::Configuration,
        build: worth_foundational::facade::ApplicationBuildIdentity,
        limits: WorthQueryApplicationLimits,
        initial_state: impl FnOnce(
                &WorthQueryBootstrapAdvancementPhase<'_>,
                &mut WorthQueryPrimaryGraphBootstrap<Schema>,
                &WorthQueryInstalledApplicationSchema<Schema>,
            ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
            + 'authoring,
    ) -> Self {
        Self {
            transition: super::transition::NoHomeProgramTransition,
            location,
            program,
            roster,
            declaration,
            configuration,
            build,
            limits,
            checkpoint_limits: Default::default(),
            commit_durability: Default::default(),
            storage_budget: worth_store_application::StorageBudgetEnvelope::DEFAULT,
            wal_group_commit_policy: Default::default(),
            opening_control: None,
            authorization_time_source: None,
            branch_authorization: None,
            fork_authorization: None,
            kms_provider: None,
            external_effect_transport: None,
            initial_state: Box::new(initial_state),
            global_initial_state: None,
        }
    }
}
impl<'authoring, Schema, Program, Transition>
    WorthQueryApplicationHomeRequest<'authoring, Schema, Program, Transition>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    /// Supply the initial global records before the Home begins serving.
    pub fn with_global_initial_state(
        mut self,
        seed: impl FnOnce(
                &mut worth_query_execution::facade::application_installation::GlobalInitialState<
                    '_,
                    Schema,
                >,
            ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
            + 'authoring,
    ) -> Self {
        self.global_initial_state = Some(Box::new(seed));
        self
    }

    /// Count or payload bytes in any one Native/World journal make a checkpoint
    /// due. Both thresholds are finite and nonzero; the original request still
    /// controls all work and memory. Defaults are 4096 entries or 64 MiB.
    pub fn with_checkpoint_limits(
        mut self,
        limits: worth_store_application::ApplicationHomeCheckpointLimits,
    ) -> Self {
        self.checkpoint_limits = limits;
        self
    }
    /// How strongly the Home's Store acknowledges each commit. Defaults to
    /// `StoreCommitDurability::StrictFullSync`.
    pub fn with_commit_durability(
        mut self,
        durability: worth_store_application::StoreCommitDurability,
    ) -> Self {
        self.commit_durability = durability;
        self
    }

    /// Configures WAL cohorts for concurrent Directory Store journal bundles.
    pub fn with_wal_group_commit_policy(
        mut self,
        policy: worth_store_application::WalGroupCommitPolicy,
    ) -> Self {
        self.wal_group_commit_policy = policy;
        self
    }
    /// Carries sealed Store certification placement into this actual opening.
    #[doc(hidden)]
    pub fn with_opening_control_for_test(
        mut self,
        control: worth_store_application::ApplicationHomeOpeningControlForTest,
    ) -> Self {
        self.opening_control = Some(control);
        self
    }

    /// Governs this Home's branches and tags by `authorization` in place of the
    /// program's `InstallableProgram::branch_authorization`: every session of
    /// the opened Home, owned, borrowed or on one of its forks, asks it for
    /// branch abilities. A configurable program binds them to the tenant,
    /// institution or site this Home is installed for.
    pub fn with_branch_authorization(
        mut self,
        authorization: super::branch_catalog::BranchAuthorization<Schema>,
    ) -> Self {
        self.branch_authorization = Some(std::sync::Arc::new(authorization));
        self
    }

    /// Governs this Home's environment forks by `authorization` in place of the
    /// program's `InstallableProgram::fork_authorization`: every session and
    /// sandbox fork of the opened Home asks it for fork abilities.
    pub fn with_fork_authorization(
        mut self,
        authorization: super::environment_fork::ForkAuthorization<Schema>,
    ) -> Self {
        self.fork_authorization = Some(std::sync::Arc::new(authorization));
        self
    }

    pub fn with_kms_provider(
        mut self,
        provider: std::sync::Arc<dyn worth_foundational::facade::KeyManagementProvider>,
    ) -> Self {
        self.kms_provider = Some(provider);
        self
    }

    /// Supplies the transport every declared external effect of this Home is
    /// dispatched and recovered through. Installed before the opened Home
    /// finishes opening or serves any request.
    pub fn with_external_effect_transport(
        mut self,
        transport: std::sync::Arc<
            dyn worth_query_execution::facade::primary_graph::WorthQueryExternalEffectTransport,
        >,
    ) -> Self {
        self.external_effect_transport = Some(transport);
        self
    }

    /// Supplies the trusted clock used when admitting and checking capabilities.
    pub fn with_authorization_time_source(
        mut self,
        source: impl Into<worth_query_execution::facade::primary_graph::WorthQueryRuntimeClock>,
    ) -> Self {
        self.authorization_time_source = Some(super::capability_calendar::replacing_source(
            self.authorization_time_source.as_ref(),
            source.into(),
        ));
        self
    }

    /// Supplies the calendar local-date grant validity is read on (for example
    /// `WorthQueryTimeZone::load_system()?`, or a fixed offset in tests). It
    /// joins the Home's trusted time basis: grants compare the local civil
    /// date of the one admission instant, never a caller-supplied date. A Home
    /// that installs a local-date grant without a calendar refuses to open.
    pub fn with_capability_calendar(
        mut self,
        calendar: impl worth_query_execution::facade::primary_graph::WorthQueryCapabilityCalendar,
    ) -> Self {
        self.authorization_time_source = Some(super::capability_calendar::with_calendar(
            self.authorization_time_source.take().or_else(|| Some(
                worth_query_execution::facade::primary_graph::WorthQueryRuntimeClock::from_admission_clock(self.limits.admission_clock().clone()),
            )),
            std::sync::Arc::new(calendar),
        ));
        self
    }

    /// Passively observe whether Store's fresh-origin gate invokes `initial_state`.
    pub(crate) fn observe_initial_state(
        mut self,
        initialized_fresh: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        let inner = self.initial_state;
        self.initial_state = Box::new(move |phase, bootstrap, schema| {
            initialized_fresh.store(true, std::sync::atomic::Ordering::SeqCst);
            inner(phase, bootstrap, schema)
        });
        self
    }
}
