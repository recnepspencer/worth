//! Closed Host integration stages; Store keeps physical and Native ownership.
use super::super::{
    application_contribution::PreparedApplicationRuntimeContributions,
    bootstrap::native_meaning::{InstalledNativeSchemaMeaning, PreparedNativeSchemaMeaning},
    program_occurrence::WorthQueryProgramActivationCell,
};
use super::*;
use crate::domain_computation::execution_runtime::{
    WorthQueryExecutionInstallationAuthority, WorthQueryExecutionRuntime,
};
use worth_query_declaration::facade::application_program::{
    ApplicationProgramDefinition, ApplicationProgramOutputsShape, ValidatedApplicationProgram,
};
use worth_query_execution_lineage::facade::ports::ApplicationInvariantProjectionAuthorityInternalPort as _;
use worth_query_installation::facade::WorthQueryInstalledApplicationProgram;
use worth_relational::facade::durability::{RecoveredRelationalRuntimeAuthority, RecoveryOutcome};
use worth_relational::facade::runtime::{
    RelationalInitialSchemaInstallationReceipt, RelationalRuntime, RelationalRuntimeDefinition,
};
mod binding;
/// Closed Host handoff of the projection already minted during Home installation.
/// It retains that authority; it does not derive authority from a runtime identity.
pub fn retain_home_invariant_projection<Schema: ApplicationSchemaComposition, Program>(
    runtime: &WorthQueryProgramApplicationRuntime<Schema, Program>,
) -> super::super::WorthQueryApplicationInvariantProjectionAuthority<Schema> {
    runtime
        .runtime()
        .inner
        .mutation_projection
        .retain_for_installation()
}
mod transition;
pub use transition::{
    PreparedHomeProgramTransitionTarget, PreparedHomeTransitionSignalProgram,
    QueryHomeProgramTransitionSourceDenial, QueryHomeTransitionPreparationDenial,
    QueryHomeTransitionPreparationRefused, QueryHomeTransitionPromotionRefused,
    QueryHomeTransitionSignalPreparationRefused, QueryHomeWorkflowDispositionDenial,
    WorthQueryHomeProgramTransitionBodyDenial, WorthQueryHomeProgramTransitionReadSource,
    WorthQueryHomeProgramTransitionTarget,
};
mod world;
pub use world::{
    QueryHomeCustodyReadmissionDenial, QueryHomeCustodyReadmissionRefused,
    QueryHomeProgramActivationDenial, QueryHomeWorldAttachmentRefused, ReadmittedHomeQueryService,
};
mod existing;
mod native;
pub use existing::{
    PreparedExistingHomeQueryRuntime, QueryExistingHomeNativeReadmissionRefused,
    QueryExistingHomeSourceAttachmentRefused, QueryExistingHomeWorldAttachmentRefused,
    ReadmittedExistingHomeNativeMeaning,
};
mod source;
pub use native::{QueryHomeNativeInstallationRefused, QueryHomeNativeReadmissionRefused};
pub use source::{
    PreparedExistingHomeSignalProgram, PreparedHomeQueryRuntime, PreparedHomeSignalProgram,
    QueryHomeAuthoredBindings, QueryHomeInitialStateDenial,
    QueryHomeSignalProgramPreparationDenial, QueryHomeSignalProgramPreparationRefused,
    QueryHomeSourceAttachmentRefused,
};

pub struct PreparedHomeApplication<Schema: ApplicationSchemaComposition, Program> {
    state: Box<HomeApplicationState<Schema, Program>>,
    invariants: Box<super::super::WorthQueryApplicationInvariantFactories<Schema>>,
}

pub struct PreparedHomeNativeMeaning<Schema: ApplicationSchemaComposition, Program> {
    state: Box<HomeApplicationState<Schema, Program>>,
    schema: Box<PreparedNativeSchemaMeaning>,
}

pub struct ReadmittedHomeNativeMeaning<Schema: ApplicationSchemaComposition, Program> {
    state: Box<HomeApplicationState<Schema, Program>>,
    schema: Box<InstalledNativeSchemaMeaning>,
    restore_work: Option<worth_relational::facade::durability::CheckpointRestoreWork>,
    activation_seed: super::super::bootstrap::WorthQueryProgramActivationSeed,
}

struct HomeApplicationState<Schema: ApplicationSchemaComposition, Program> {
    runtime: WorthQueryExecutionRuntime,
    authority: WorthQueryExecutionInstallationAuthority,
    installed: WorthQueryInstalledApplicationSchema<Schema>,
    program: WorthQueryInstalledApplicationProgram<Schema, Program>,
    supported: Vec<WorthQuerySupportedProgramRecord>,
    support: program_admission::WorthQueryAdmittedProgramSupport<Schema>,
    pending: PreparedApplicationRuntimeContributions<Schema>,
    activation: WorthQueryProgramActivationCell,
    transition_installation: Option<
        worth_proof::AdmittedHomeProgramTransitionSuccessor<
            worth_foundational::facade::HomeProgramTransitionInstallationBinding,
        >,
    >,
    limits: WorthQueryApplicationLimits,
    build_identity: worth_foundational::facade::ApplicationBuildIdentity,
    authorization_time_source:
        Option<crate::domain_computation::runtime_time::WorthQueryRuntimeClock>,
}

/// Installs actual schema/program meaning before Store construction starts.
/// This integration door is closed to the sole Host Home composition module.
pub fn prepare_home_program<Schema, Program>(
    program: ValidatedApplicationProgram<Schema, Program>,
    roster: WorthQueryApplicationProgramRoster<'_, Schema>,
    declaration: ApplicationSchemaDeclaration<Schema>,
    configuration: <Program::Contributions as WorthQueryApplicationContributionTuple<Schema>>::Configuration,
    build_identity: worth_foundational::facade::ApplicationBuildIdentity,
    limits: WorthQueryApplicationLimits,
    authorization_time_source: Option<
        crate::domain_computation::runtime_time::WorthQueryRuntimeClock,
    >,
) -> Result<PreparedHomeApplication<Schema, Program>, WorthQueryApplicationPreparationDenial>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema> + 'static,
    Program::Outputs:
        ApplicationProgramOutputsShape<Schema> + WorthQueryApplicationProgramRoots<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    let limits = limits.bind_runtime_clock(authorization_time_source.as_ref());
    let authorization_time_source = Some(authorization_time_source.unwrap_or_else(|| {
        crate::domain_computation::runtime_time::WorthQueryRuntimeClock::from_admission_clock(
            limits.admission_clock().clone(),
        )
    }));
    let mut admitted = None;
    let prepared_meaning::PreparedInstalledMeaning {
        runtime,
        authority,
        installed,
        admitted_program_support,
        configured,
    } = prepared_meaning::prepare::<Schema, Program::Contributions>(
        declaration,
        configuration,
        &limits,
        Some(Box::new(|installed_schema| {
            let (support, installed, supported) =
                program::assembly::admit_program_roster(program, roster, installed_schema)?;
            admitted = Some((installed, supported));
            Ok(support)
        })),
    )?;
    let (invariants, pending, activation) = contribution_preparation::prepare(
        configured,
        &runtime,
        &installed,
        &admitted_program_support,
    )?;
    let support = admitted_program_support
        .ok_or(WorthQueryApplicationPreparationDenial::ProgramAdmissionIncomplete)?;
    let (program, supported) =
        admitted.ok_or(WorthQueryApplicationPreparationDenial::ProgramAdmissionIncomplete)?;
    Ok(PreparedHomeApplication {
        state: Box::new(HomeApplicationState {
            runtime,
            authority,
            installed,
            program,
            supported,
            support,
            pending,
            activation,
            transition_installation: None,
            limits,
            build_identity,
            authorization_time_source,
        }),
        invariants: Box::new(invariants),
    })
}

impl<Schema: ApplicationSchemaComposition, Program> PreparedHomeApplication<Schema, Program> {
    pub fn home_relational_definition(&self) -> RelationalRuntimeDefinition {
        let limits = &self.state.limits;
        let mut builder = worth_relational::facade::runtime::RelationalRuntimeApi::builder()
            .profile(limits.profile.relational_profile());
        if let Some(publication) = limits
            .profile
            .publication_override(limits.maximum_publication_records)
        {
            builder = builder.publication(publication);
        }
        if let Some(budget) = limits.residency_budget {
            builder = builder.residency_budget(budget);
        }
        builder.resolve()
    }
}

impl<Schema: ApplicationSchemaComposition, Program> PreparedHomeNativeMeaning<Schema, Program> {
    pub fn home_initial_schema_receipt(&self) -> &RelationalInitialSchemaInstallationReceipt {
        &self.schema.receipt
    }
}
