//! Process-local policy and authoring inputs for one application Home.
use worth_foundational::facade::{ApplicationBuildIdentity, ExecutionRequestPolicy};
use worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchemaComposition,
};
use worth_query_execution::facade::application_home_integration::SignalRuntimePolicy;
use worth_query_execution::facade::{
    application_contribution::{
        WorthQueryApplicationContributionTuple, WorthQueryBootstrapAdvancementPhase,
    },
    application_installation::{WorthQueryApplicationLimits, WorthQueryApplicationProgramRoster},
    primary_graph::{
        WorthQueryExternalEffectTransport, WorthQueryPrimaryGraphBootstrap,
        WorthQueryPrimaryGraphInstallationDenial, WorthQueryRuntimeClock,
    },
};
use worth_query_installation::facade::WorthQueryInstalledApplicationSchema;
use worth_runtime_bridge::facade::{
    BridgeDiagnosticsPolicyBaseline, BridgeDiagnosticsRetentionBudget, BridgeDiagnosticsTier,
    BridgeRuntimePolicy, BridgeRuntimePosture,
};
use worth_runtime_world::facade::RuntimeWorldBudgetDenial;
use worth_store_application::ApplicationHomeCheckpointLimits;

use super::DEFAULT_HOST_EXECUTION_POLICY;

mod program_defaults;
mod storage;

type InitialStateFn<'authoring, Schema> = Box<
    dyn FnOnce(
            &WorthQueryBootstrapAdvancementPhase<'_>,
            &mut WorthQueryPrimaryGraphBootstrap<Schema>,
            &WorthQueryInstalledApplicationSchema<Schema>,
        ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
        + 'authoring,
>;

pub(super) type GlobalInitialStateFn<'authoring, S> = Box<
    dyn FnOnce(
            &mut worth_query_execution::facade::application_installation::GlobalInitialState<'_, S>,
        ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
        + 'authoring,
>;

/// Configuration for [`super::WorthQueryApplicationHome::open_directory`] and
/// [`super::WorthQueryApplicationHome::open_memory`].
pub struct WorthQueryHomeConfig<'authoring, Schema, Program>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    pub(super) build: ApplicationBuildIdentity,
    pub(super) configuration:
        <Program::Contributions as WorthQueryApplicationContributionTuple<Schema>>::Configuration,
    pub(super) clock: WorthQueryAdmissionClock,
    pub(super) execution_policy: ExecutionRequestPolicy,
    execution_placement: Option<worth_execution::workers::ExecutionPlacement>,
    execution_authority: Option<std::sync::Arc<worth_execution::ExecutionAuthority>>,
    runtime_posture: BridgeRuntimePosture,
    diagnostics_tier: BridgeDiagnosticsTier,
    diagnostics_retention_budget: Option<BridgeDiagnosticsRetentionBudget>,
    signal_policy: Option<SignalRuntimePolicy>,
    limits: Option<WorthQueryApplicationLimits>,
    pub(super) checkpoint_limits: ApplicationHomeCheckpointLimits,
    pub(super) commit_durability: worth_store_application::StoreCommitDurability,
    pub(super) storage_budget: worth_store_application::StorageBudgetEnvelope,
    pub(super) opening_control:
        Option<worth_store_application::ApplicationHomeOpeningControlForTest>,
    pub(super) wal_group_commit_policy: worth_store_application::WalGroupCommitPolicy,
    pub(super) roster: WorthQueryApplicationProgramRoster<'authoring, Schema>,
    pub(super) authorization_time_source: Option<WorthQueryRuntimeClock>,
    pub(super) capability_calendar: Option<
        std::sync::Arc<
            dyn worth_query_execution::facade::primary_graph::WorthQueryCapabilityCalendar,
        >,
    >,
    pub(super) merge_policies: Option<crate::program::MergePolicyCheck<Schema>>,
    pub(super) external_effect_transport:
        Option<std::sync::Arc<dyn WorthQueryExternalEffectTransport>>,
    pub(super) kms_provider: super::secret_custody::HomeKeyProvider,
    pub(super) cross_branch: super::cross_branch::ConfiguredProjections<Schema, Program>,
    pub(super) branch_authorization: Option<super::branch_catalog::BranchAuthorization<Schema>>,
    pub(super) fork_authorization: Option<super::environment_fork::ForkAuthorization<Schema>>,
    pub(super) initial_state: InitialStateFn<'authoring, Schema>,
    pub(super) global_initial_state: Option<GlobalInitialStateFn<'authoring, Schema>>,
    initial_state_rows: u64,
}

impl<'authoring, Schema, Program> WorthQueryHomeConfig<'authoring, Schema, Program>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    /// Starts a bounded serial desktop Home configuration with default
    /// contribution configuration, system clock, and finite budgets.
    pub fn desktop_default(build: ApplicationBuildIdentity) -> Self
    where
        <Program::Contributions as WorthQueryApplicationContributionTuple<Schema>>::Configuration:
            Default,
    {
        Self::new(build, Default::default())
    }

    /// Starts a bounded serial Home configuration with an explicit contribution
    /// configuration tuple.
    pub fn new(
        build: ApplicationBuildIdentity,
        configuration: <Program::Contributions as WorthQueryApplicationContributionTuple<Schema>>::Configuration,
    ) -> Self {
        Self {
            build,
            configuration,
            clock: WorthQueryAdmissionClock::system(),
            execution_policy: DEFAULT_HOST_EXECUTION_POLICY,
            execution_placement: None,
            execution_authority: None,
            runtime_posture: BridgeRuntimePosture::Operational,
            diagnostics_tier: BridgeDiagnosticsTier::Standard,
            diagnostics_retention_budget: None,
            signal_policy: None,
            limits: None,
            checkpoint_limits: ApplicationHomeCheckpointLimits::default(),
            commit_durability: worth_store_application::StoreCommitDurability::StrictFullSync,
            storage_budget: worth_store_application::StorageBudgetEnvelope::DEFAULT,
            opening_control: None,
            wal_group_commit_policy: Default::default(),
            roster: WorthQueryApplicationProgramRoster::new(),
            authorization_time_source: None,
            capability_calendar: None,
            merge_policies: None,
            external_effect_transport: None,
            kms_provider: None,
            cross_branch: Default::default(),
            branch_authorization: None,
            fork_authorization: None,
            initial_state: Box::new(|_, _, _| Ok(())),
            global_initial_state: None,
            initial_state_rows: 0,
        }
    }

    /// Attach Store's receiver-owned opening control to this Home.
    #[doc(hidden)]
    pub fn with_opening_control_for_test(
        mut self,
        control: worth_store_application::ApplicationHomeOpeningControlForTest,
    ) -> Self {
        self.opening_control = Some(control);
        self
    }

    /// Governs this installation's named branches, tags and their protection
    /// by `authorization` in place of the program's
    /// `InstallableProgram::branch_authorization`, in every session of the Home:
    /// borrowed, owned or on one of its forks. A configurable program binds its
    /// branch abilities to the tenant, institution or site this Home is
    /// installed for. Use [`Self::with_fork_authorization`] to bind environment
    /// fork abilities alongside it.
    pub fn with_branch_authorization(
        mut self,
        authorization: super::branch_catalog::BranchAuthorization<Schema>,
    ) -> Self {
        self.branch_authorization = Some(authorization);
        self
    }

    /// Governs this installation's environment forks by `authorization` in
    /// place of the program's `InstallableProgram::fork_authorization`, in
    /// every session and sandbox fork of the Home.
    pub fn with_fork_authorization(
        mut self,
        authorization: super::environment_fork::ForkAuthorization<Schema>,
    ) -> Self {
        self.fork_authorization = Some(authorization);
        self
    }

    /// Replaces the admission clock used by default bounded limits.
    pub fn with_clock(mut self, clock: WorthQueryAdmissionClock) -> Self {
        self.clock = clock;
        self
    }

    /// Selects the worker posture while keeping the Home's work and memory ceilings.
    pub const fn with_execution_placement(
        mut self,
        placement: worth_execution::workers::ExecutionPlacement,
    ) -> Self {
        self.execution_policy = placement.apply_to(self.execution_policy);
        self.execution_placement = Some(placement);
        self
    }

    /// Replaces the bounded execution policy used during bootstrap open.
    pub const fn with_execution_policy(mut self, policy: ExecutionRequestPolicy) -> Self {
        self.execution_policy = policy;
        self.execution_placement = None;
        self
    }

    /// Installs the process execution authority for leased World requests.
    /// The World admits its installed request policy against this authority.
    pub fn with_execution_authority(
        mut self,
        authority: std::sync::Arc<worth_execution::ExecutionAuthority>,
    ) -> Self {
        self.execution_authority = Some(authority);
        self
    }

    /// Selects the Bridge execution and artifact posture. Defaults to Operational.
    pub fn with_runtime_posture(mut self, posture: BridgeRuntimePosture) -> Self {
        self.runtime_posture = posture;
        self
    }

    /// Selects Bridge diagnostics retention and the tier used by managed truth reads.
    /// Defaults to Standard independently of the runtime posture.
    pub fn with_diagnostics_tier(mut self, tier: BridgeDiagnosticsTier) -> Self {
        self.diagnostics_tier = tier;
        self
    }

    /// Overrides the Bridge retention limits for diagnostics records.
    pub fn with_bridge_diagnostics_retention_budget(
        mut self,
        budget: BridgeDiagnosticsRetentionBudget,
    ) -> Self {
        self.diagnostics_retention_budget = Some(budget);
        self
    }

    /// Supplies Signal's runtime policy, including its parallel admission and
    /// conditional evaluation budget.
    pub fn with_signal_policy(mut self, policy: SignalRuntimePolicy) -> Self {
        self.signal_policy = Some(policy);
        self
    }

    /// Replaces the default bounded serial application limits.
    pub fn with_limits(mut self, limits: WorthQueryApplicationLimits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// Replaces the journal checkpoint thresholds.
    pub const fn with_checkpoint_limits(
        mut self,
        checkpoint_limits: ApplicationHomeCheckpointLimits,
    ) -> Self {
        self.checkpoint_limits = checkpoint_limits;
        self
    }

    /// Declares how strongly each commit is acknowledged:
    /// `StrictFullSync` (default; power-loss durable), `BarrierSync`
    /// (ordered-crash durable where the platform has a weaker barrier) or
    /// `CheckpointSync { interval }` (process-crash durable between full
    /// flushes). Every commit's acknowledgement reports what it reached.
    pub const fn commit_durability(
        mut self,
        durability: worth_store_application::StoreCommitDurability,
    ) -> Self {
        self.commit_durability = durability;
        self
    }

    /// Configures WAL cohorts for concurrent Directory Store journal bundles.
    pub const fn wal_group_commit_policy(
        mut self,
        policy: worth_store_application::WalGroupCommitPolicy,
    ) -> Self {
        self.wal_group_commit_policy = policy;
        self
    }

    /// Supplies additional rostered programs supported alongside `Program`.
    pub fn with_roster(
        mut self,
        roster: WorthQueryApplicationProgramRoster<'authoring, Schema>,
    ) -> Self {
        self.roster = roster;
        self
    }

    /// Supplies the trusted clock used when admitting and checking capabilities.
    pub fn with_authorization_time_source(
        mut self,
        source: impl Into<WorthQueryRuntimeClock>,
    ) -> Self {
        self.authorization_time_source = Some(source.into());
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
        self.capability_calendar = Some(std::sync::Arc::new(calendar));
        self
    }

    /// Supplies the transport every declared external effect of this Home is
    /// dispatched and recovered through. The opened Home carries it before it
    /// serves any request, on a Memory and a Directory Home alike. A Home
    /// opened without one commits each emitted effect to its outbox without
    /// contacting anyone, and refuses to redispatch it.
    pub fn with_external_effect_transport(
        mut self,
        transport: std::sync::Arc<dyn WorthQueryExternalEffectTransport>,
    ) -> Self {
        self.external_effect_transport = Some(transport);
        self
    }

    /// Supplies the one-time initial state seeder invoked only when creating a
    /// fresh Home (never replayed when reopening an existing Home).
    pub fn with_initial_state(
        mut self,
        initial_state: impl FnOnce(
                &WorthQueryBootstrapAdvancementPhase<'_>,
                &mut WorthQueryPrimaryGraphBootstrap<Schema>,
                &WorthQueryInstalledApplicationSchema<Schema>,
            ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
            + 'authoring,
    ) -> Self {
        self.initial_state = Box::new(initial_state);
        self
    }
    /// Declares the expected number of entity and relation rows in the initial
    /// state. The desktop opener budgets work for this population, including
    /// its canonical publication and indexes. Serving requests keep the
    /// installed execution policy.
    pub const fn with_initial_state_rows(mut self, rows: u64) -> Self {
        self.initial_state_rows = rows;
        self
    }

    /// Seeds the Home's global records in one commit before it begins serving.
    /// A reopened Home with a published global commit skips this callback.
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

    pub(super) fn opening_execution_policy(&self) -> ExecutionRequestPolicy {
        super::seed_work::opening_policy(self.execution_policy, self.initial_state_rows)
    }

    pub(super) fn prepare_limits(
        &mut self,
    ) -> Result<WorthQueryApplicationLimits, RuntimeWorldBudgetDenial> {
        let mut limits = match self.limits.take() {
            Some(limits) => match self.execution_placement {
                Some(placement) => limits.with_execution_placement(placement),
                None => limits,
            },
            None => WorthQueryApplicationLimits::bounded_serial(self.clock.clone())
                .with_execution_policy(self.execution_policy)
                .install()?,
        };
        let bridge_policy = match self.runtime_posture {
            BridgeRuntimePosture::Operational => BridgeRuntimePolicy::operational(),
            BridgeRuntimePosture::Development => BridgeRuntimePolicy::development(),
            BridgeRuntimePosture::Forensic => BridgeRuntimePolicy::forensic(),
        };
        let diagnostics = match self.diagnostics_retention_budget {
            Some(budget) => BridgeDiagnosticsPolicyBaseline::new(self.diagnostics_tier, budget),
            None => BridgeDiagnosticsPolicyBaseline::for_tier(self.diagnostics_tier),
        };
        limits = limits.with_bridge_policy(bridge_policy.with_diagnostics(diagnostics));
        if let Some(policy) = self.signal_policy {
            limits = limits.with_signal_policy(policy);
        }
        if let Some(authority) = self.execution_authority.take() {
            limits = limits.with_execution_authority(authority);
        }
        Ok(limits)
    }
}
