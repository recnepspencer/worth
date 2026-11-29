//! One-line Directory Home opening and clean retirement with explicit finite policy.
use std::fmt;
use std::num::NonZeroUsize;
use std::path::PathBuf;

use worth_foundational::facade::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_query_declaration::facade::{
    application_program::{
        ApplicationProgramAuthoring, ApplicationProgramDefinition, ApplicationProgramOutputsShape,
        ApplicationProgramValidationDenial,
    },
    application_schema::{
        ApplicationSchema, ApplicationSchemaComposition, ApplicationSchemaDeclarationDenial,
    },
};
use worth_query_execution::facade::{
    application_contribution::{
        with_bootstrap_advancement, WorthQueryAdvancementDenial,
        WorthQueryApplicationContributionTuple,
    },
    application_installation::WorthQueryApplicationProgramRoots,
    primary_graph::WorthQueryRuntimeClock,
};
use worth_runtime_world::facade::RuntimeWorldBudgetDenial;
use worth_store_application::ApplicationHomeCloseOutcome;

use super::{
    WorthQueryApplicationHome, WorthQueryApplicationHomeCloseRefused,
    WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeOpenRefused,
    WorthQueryApplicationHomeRequest, WorthQueryHomeClosePolicyRefused, WorthQueryHomeConfig,
};

/// Explicit finite work ceiling used by default Host bootstrap, session, and
/// clean-close operations when the caller does not override the policy.
///
/// Reopening a Directory Home rebuilds its admission image from retained
/// history, and the first requests after a reopen may admit more of it. That
/// reconstructive work grows with the history the default limits retain
/// (about 5M units for a freshly seeded Home plus about 0.5M per retained
/// commit), so the ceiling must cover the full default retention and
/// checkpoint windows rather than one ordinary request. It stays finite.
pub const DEFAULT_HOST_EXECUTION_WORK_CEILING: u64 = 1 << 32;

/// Explicit bounded serial execution policy used by default Host DX helpers.
pub const DEFAULT_HOST_EXECUTION_POLICY: ExecutionRequestPolicy = ExecutionRequestPolicy::new(
    ExecutionPosture::Serial,
    DeterminismContract::CanonicalBitwise,
    ExecutionBudget::new(
        NonZeroUsize::MIN,
        None,
        Some(DEFAULT_HOST_EXECUTION_WORK_CEILING),
    ),
);

/// Exact typed refusal from [`WorthQueryApplicationHome::open_directory`] or
/// [`WorthQueryApplicationHome::open_memory`], preserving any retained Home
/// opening custody intact.
#[must_use = "opening refusal may retain physical Home custody for recovery or close"]
pub enum WorthQueryDirectoryOpenDenial<Schema: ApplicationSchemaComposition, Program> {
    SchemaDeclaration(ApplicationSchemaDeclarationDenial),
    ProgramValidation(ApplicationProgramValidationDenial),
    Limits(RuntimeWorldBudgetDenial),
    Advancement(WorthQueryAdvancementDenial),
    Home(WorthQueryApplicationHomeOpenRefused<Schema, Program>),
}

impl<Schema: ApplicationSchemaComposition, Program> WorthQueryDirectoryOpenDenial<Schema, Program> {
    /// Borrows the underlying Home opening refusal when opening progressed past
    /// declaration, program validation, limits, and bootstrap admission.
    pub fn home_refusal(&self) -> Option<&WorthQueryApplicationHomeOpenRefused<Schema, Program>> {
        match self {
            Self::Home(refused) => Some(refused),
            _ => None,
        }
    }

    /// Unwraps the underlying Home opening refusal so callers can inspect
    /// recovery posture or close retained custody.
    pub fn into_home_refusal(
        self,
    ) -> Result<WorthQueryApplicationHomeOpenRefused<Schema, Program>, Self> {
        match self {
            Self::Home(refused) => Ok(refused),
            other => Err(other),
        }
    }
}

impl<Schema: ApplicationSchemaComposition, Program> fmt::Debug
    for WorthQueryDirectoryOpenDenial<Schema, Program>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SchemaDeclaration(cause) => {
                f.debug_tuple("SchemaDeclaration").field(cause).finish()
            }
            Self::ProgramValidation(cause) => {
                f.debug_tuple("ProgramValidation").field(cause).finish()
            }
            Self::Limits(cause) => f.debug_tuple("Limits").field(cause).finish(),
            Self::Advancement(cause) => f.debug_tuple("Advancement").field(cause).finish(),
            Self::Home(cause) => f.debug_tuple("Home").field(cause).finish(),
        }
    }
}

impl<Schema: ApplicationSchemaComposition, Program> fmt::Display
    for WorthQueryDirectoryOpenDenial<Schema, Program>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SchemaDeclaration(cause) => write!(f, "schema declaration failed: {cause:?}"),
            Self::ProgramValidation(cause) => write!(f, "program validation failed: {cause:?}"),
            Self::Limits(cause) => write!(f, "application limits refused: {cause:?}"),
            Self::Advancement(cause) => write!(f, "bootstrap advancement refused: {cause}"),
            Self::Home(cause) => write!(f, "home open refused: {cause}"),
        }
    }
}

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema> + 'static,
    Program::Outputs:
        ApplicationProgramOutputsShape<Schema> + WorthQueryApplicationProgramRoots<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    /// Opens or creates a persistent Directory Home in one call using explicit
    /// finite budgets. Inspect [`Self::open_disposition`] to distinguish fresh
    /// creation (`Created`) from reopening (`Opened`).
    pub fn open_directory<'authoring>(
        path: impl Into<PathBuf>,
        config: WorthQueryHomeConfig<'authoring, Schema, Program>,
    ) -> Result<Self, WorthQueryDirectoryOpenDenial<Schema, Program>> {
        Self::open_location(
            WorthQueryApplicationHomeLocation::Directory(path.into()),
            config,
        )
    }

    /// Opens an in-memory Home in one call using the same configuration builder.
    pub fn open_memory<'authoring>(
        config: WorthQueryHomeConfig<'authoring, Schema, Program>,
    ) -> Result<Self, WorthQueryDirectoryOpenDenial<Schema, Program>> {
        Self::open_location(WorthQueryApplicationHomeLocation::MemoryOnly, config)
    }

    fn open_location<'authoring>(
        location: WorthQueryApplicationHomeLocation,
        mut config: WorthQueryHomeConfig<'authoring, Schema, Program>,
    ) -> Result<Self, WorthQueryDirectoryOpenDenial<Schema, Program>> {
        use WorthQueryDirectoryOpenDenial as Denial;
        let declaration = Schema::declaration().map_err(Denial::SchemaDeclaration)?;
        let program = ApplicationProgramAuthoring::<Schema, Program>::begin()
            .with_schema(&declaration)
            .validated_program()
            .map_err(Denial::ProgramValidation)?;
        let limits = config.prepare_limits().map_err(Denial::Limits)?;
        let admission_clock = limits.admission_clock().clone();
        let mut request = WorthQueryApplicationHomeRequest::new(
            location,
            program,
            config.roster,
            declaration,
            config.configuration,
            config.build,
            limits,
            config.initial_state,
        )
        .with_checkpoint_limits(config.checkpoint_limits);
        let source = config
            .authorization_time_source
            .unwrap_or_else(|| WorthQueryRuntimeClock::from_admission_clock(admission_clock));
        request.authorization_time_source = Some(match config.capability_calendar {
            Some(calendar) => super::capability_calendar::with_calendar(Some(source), calendar),
            None => source,
        });
        let home = with_bootstrap_advancement(config.execution_policy, |phase| {
            request.open_in_advancement(&phase)
        })
        .map_err(Denial::Advancement)?
        .map_err(Denial::Home)?;
        Ok(home)
    }
}

impl<Schema: ApplicationSchema, Program: 'static> WorthQueryApplicationHome<Schema, Program> {
    /// Cleanly retires this Directory Home under [`DEFAULT_HOST_EXECUTION_POLICY`].
    pub fn close_clean(
        self,
    ) -> Result<
        ApplicationHomeCloseOutcome,
        WorthQueryHomeClosePolicyRefused<
            Self,
            WorthQueryApplicationHomeCloseRefused<Schema, Program>,
        >,
    > {
        self.close_clean_with_policy(DEFAULT_HOST_EXECUTION_POLICY)
    }

    /// Cleanly retires this Directory Home under an explicit execution policy.
    pub fn close_clean_with_policy(
        self,
        policy: ExecutionRequestPolicy,
    ) -> Result<
        ApplicationHomeCloseOutcome,
        WorthQueryHomeClosePolicyRefused<
            Self,
            WorthQueryApplicationHomeCloseRefused<Schema, Program>,
        >,
    > {
        let (outcome, retired_query) = self.close_with_policy(policy)?.into_parts();
        if let Some(retired) = retired_query {
            retired.reclaim();
        }
        Ok(outcome)
    }
}
