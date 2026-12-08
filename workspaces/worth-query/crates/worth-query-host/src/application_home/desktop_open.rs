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
        ApplicationSchemaComposition, ApplicationSchemaDeclaration,
        ApplicationSchemaDeclarationDenial,
    },
};
use worth_query_execution::facade::{
    application_contribution::{
        with_bootstrap_advancement, WorthQueryAdvancementDenial,
        WorthQueryApplicationContributionTuple,
    },
    application_installation::WorthQueryApplicationProgramRoots,
    branch_merge::WorthQueryBranchMergeDenial,
    primary_graph::WorthQueryRuntimeClock,
};
use worth_runtime_world::facade::RuntimeWorldBudgetDenial;

use super::{
    WorthQueryApplicationHome, WorthQueryApplicationHomeLocation,
    WorthQueryApplicationHomeOpenRefused, WorthQueryApplicationHomeRequest, WorthQueryHomeConfig,
};

/// Finite work ceiling for the default desktop Home's opening, sessions, and
/// clean close. Sessions inherit a configured finite Home work ceiling.
/// A declared initial state adds work only to opening.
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
    /// The program declares a merge policy its schema cannot hold.
    MergePolicies(WorthQueryBranchMergeDenial),
    CrossBranch(super::WorthQueryCrossBranchHomeDenial),
    BlobCustody(super::storage::BlobError),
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

    /// The operation installed without an authorization contract, when that
    /// is why the Home did not open.
    pub fn missing_authorization_contract(&self) -> Option<&str> {
        self.home_refusal()?.missing_authorization_contract()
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
            Self::MergePolicies(cause) => f.debug_tuple("MergePolicies").field(cause).finish(),
            Self::CrossBranch(cause) => f.debug_tuple("CrossBranch").field(cause).finish(),
            Self::BlobCustody(cause) => f.debug_tuple("BlobCustody").field(cause).finish(),
            Self::Limits(cause) => f.debug_tuple("Limits").field(cause).finish(),
            Self::Advancement(cause) => f.debug_tuple("Advancement").field(cause).finish(),
            Self::Home(cause) => f.debug_tuple("Home").field(cause).finish(),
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
        let cross_branch = std::mem::take(&mut config.cross_branch);
        let declaration =
            ApplicationSchemaDeclaration::from_schema_owner().map_err(Denial::SchemaDeclaration)?;
        if let Some(check) = config.merge_policies {
            check(&declaration).map_err(Denial::MergePolicies)?;
        }
        let program = ApplicationProgramAuthoring::<Schema, Program>::begin()
            .with_schema(&declaration)
            .validated_program()
            .map_err(Denial::ProgramValidation)?;
        let limits = config.prepare_limits().map_err(Denial::Limits)?;
        let admission_clock = limits.admission_clock().clone();
        let opening_policy = config.opening_execution_policy();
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
        .with_checkpoint_limits(config.checkpoint_limits)
        .with_commit_durability(config.commit_durability)
        .with_wal_group_commit_policy(config.wal_group_commit_policy);
        request.storage_budget = config.storage_budget;
        request.global_initial_state = config.global_initial_state;
        request.kms_provider = config.kms_provider;
        if let Some(control) = config.opening_control {
            request = request.with_opening_control_for_test(control);
        }
        if let Some(authorization) = config.branch_authorization {
            request = request.with_branch_authorization(authorization);
        }
        if let Some(authorization) = config.fork_authorization {
            request = request.with_fork_authorization(authorization);
        }
        if let Some(transport) = config.external_effect_transport {
            request = request.with_external_effect_transport(transport);
        }
        let source = config
            .authorization_time_source
            .unwrap_or_else(|| WorthQueryRuntimeClock::from_admission_clock(admission_clock));
        request.authorization_time_source = Some(match config.capability_calendar {
            Some(calendar) => super::capability_calendar::with_calendar(Some(source), calendar),
            None => source,
        });
        let home =
            with_bootstrap_advancement(opening_policy, |phase| request.open_in_advancement(&phase))
                .map_err(Denial::Advancement)?
                .map_err(Denial::Home)?;
        home.install_blob_authoring().map_err(Denial::BlobCustody)?;
        cross_branch.install(&home).map_err(Denial::CrossBranch)?;
        Ok(home)
    }
}

worth_query_admission::query_denial_report!(
    impl [Schema: ApplicationSchemaComposition + 'static, Program: 'static]
    WorthQueryDirectoryOpenDenial<Schema, Program>, "query.host.directory.open", "The directory Home could not open.",
    match {
        Self::SchemaDeclaration(_) | Self::ProgramValidation(_) => (InvalidInput),
        Self::MergePolicies(cause) => (from cause),
        Self::CrossBranch(cause) => (from cause),
        Self::BlobCustody(_) => (Indeterminate),
        Self::Limits(cause) => (from cause),
        Self::Advancement(cause) => (from cause),
        Self::Home(cause) => (from cause),
    }
);
