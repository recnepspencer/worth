//! Why a fork operation refused.

use crate::application_home::HomeForkDenial;
use worth_execution::report::{Disposition, RetryHint};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementDenial,
    application_home_integration::WorthQueryEnvironmentBranchDenial,
    eligibility::WorthQueryAbilityEligibilityDenial,
    primary_graph::{
        WorthQueryCommittedDispatchOutboxReadDenial, WorthQueryOriginalOperationDenial,
        WorthQueryProductBranchAdmissionDenial, WorthQuerySelectedProgramInspectionDenial,
    },
    product::WorthQueryApplicationProductBranchCloseDenial,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationProgramAdoptionPreparationDenial,
    WorthQueryApplicationProgramInspectionDenial,
};
use worth_runtime_world::facade::{
    ProductBranchInventoryDenial, RuntimeWorldBranchAdmissionDenial, RuntimeWorldServiceDenial,
};

use super::ForkAbility;

#[derive(Debug)]
pub enum ForkDenial {
    /// The origin could not be resolved.
    Origin(crate::application_home::branch_catalog::BranchDenial),
    /// The program names no such ability, so nobody holds it.
    AbilityNotDeclared(ForkAbility),
    /// The program names no ability for sending this effect class from a
    /// scoped fork, so no scoped fork sends it.
    EffectAbilityNotDeclared(String),
    /// The forker does not hold the ability for sending this effect class.
    EffectAbilityDenied(String),
    /// The fork's own effects still await their external owners' answers.
    /// Each is named by its correlation token; the fork is unchanged.
    UnsettledBranchEffects(Vec<[u8; 32]>),
    AbilityDenied(ForkAbility),
    Ability(WorthQueryAbilityEligibilityDenial),
    AuthenticationExpired,
    /// Only the principal that created the fork may do this.
    NotForker,
    /// The principal belongs to another Home or another clock.
    ForeignPrincipal,
    /// No open fork has this name.
    NotFound,
    /// The lease is over, or the fork was discarded.
    ForkExpired,
    LeaseStillActive,
    Original(WorthQueryOriginalOperationDenial),
    OriginalClose(
        worth_query_publication::facade::application_entry::WorthQueryOperationCloseDenial,
    ),
    /// The fork was recorded with the other posture, which never changes.
    PostureMismatch,
    /// The fork ran a dry run. It can be opened only as one.
    DryRunOnly,
    /// No dry run to this program happened on the fork.
    NotDryRun,
    /// The fork's policy does not let one principal act as another.
    ImpersonationNotAllowed,
    /// The session does not act in this fork.
    ForeignSession,
    ClockUnavailable,
    /// A lease this long cannot be represented.
    LeaseUnrepresentable,
    /// The fork already runs the migration's target program.
    AlreadyRunsProgram,
    /// The Home does not roster the migration's target program.
    ProgramNotRostered,
    /// The migration was refused and the fork is unchanged.
    MigrationRefused(WorthQueryApplicationProgramAdoptionPreparationDenial),
    /// The migration's own preparation refused.
    MigrationPreparation(Box<dyn worth_execution::report::Reportable + Send>),
    /// The migration published nothing and the fork is unchanged.
    MigrationUnpublished,
    /// The migration's outcome is decided by the fork's branch on reopening.
    MigrationUnsettled,
    Catalog(HomeForkDenial),
    Advancement(WorthQueryAdvancementDenial),
    Branch(WorthQueryEnvironmentBranchDenial),
    BranchSelection(WorthQueryProductBranchAdmissionDenial),
    BranchObservation(RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>),
    BranchInventory(RuntimeWorldServiceDenial<ProductBranchInventoryDenial>),
    BranchClose(WorthQueryApplicationProductBranchCloseDenial),
    ProgramInspection(WorthQueryApplicationProgramInspectionDenial),
    SelectedProgram(WorthQuerySelectedProgramInspectionDenial),
    Outbound(WorthQueryCommittedDispatchOutboxReadDenial),
}

impl From<HomeForkDenial> for ForkDenial {
    fn from(cause: HomeForkDenial) -> Self {
        match cause {
            HomeForkDenial::ForkExpired | HomeForkDenial::ParentUnavailable => Self::ForkExpired,
            HomeForkDenial::ForkUnknown => Self::NotFound,
            cause => Self::Catalog(cause),
        }
    }
}

impl From<WorthQueryAdvancementDenial> for ForkDenial {
    fn from(cause: WorthQueryAdvancementDenial) -> Self {
        Self::Advancement(cause)
    }
}

impl From<WorthQueryApplicationProgramInspectionDenial> for ForkDenial {
    fn from(cause: WorthQueryApplicationProgramInspectionDenial) -> Self {
        Self::ProgramInspection(cause)
    }
}

worth_query_admission::query_denial_report!(
    ForkDenial, "query.host.fork", "The fork operation was refused.",
    match {
        Self::AbilityNotDeclared(_) | Self::AbilityDenied(_) | Self::NotForker
        | Self::EffectAbilityNotDeclared(_) | Self::EffectAbilityDenied(_)
        | Self::ForeignPrincipal | Self::ImpersonationNotAllowed | Self::ForeignSession
        | Self::PostureMismatch | Self::DryRunOnly => (Authorization),
        Self::AuthenticationExpired => (Authorization, Disposition::Retry(RetryHint::WithFreshAuthority)),
        Self::NotFound => (NotFound),
        Self::ForkExpired | Self::LeaseStillActive | Self::NotDryRun | Self::AlreadyRunsProgram | Self::MigrationUnpublished => (Conflict),
        Self::UnsettledBranchEffects(_) => (code "query.host.fork.unsettled_branch_effects", Conflict),
        Self::LeaseUnrepresentable | Self::ProgramNotRostered => (InvalidInput),
        Self::ClockUnavailable => (Unavailable, Disposition::Retry(RetryHint::AfterBackoff)),
        Self::MigrationUnsettled => (Indeterminate, Disposition::Escalate),
        Self::MigrationPreparation(cause) => (from cause.as_ref()),
        Self::Original(cause) => (from cause),
        Self::OriginalClose(cause) => (from cause),
        Self::Origin(cause) => (from cause),
        Self::Ability(cause) => (from cause),
        Self::Catalog(cause) => (from cause),
        Self::Advancement(cause) => (from cause),
        Self::Branch(cause) => (from cause),
        Self::BranchSelection(cause) => (from cause),
        Self::BranchObservation(cause) => (from cause),
        Self::BranchInventory(cause) => (from cause),
        Self::BranchClose(WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled) => (code "query.host.fork.obligation_unsettled", Conflict),
        Self::BranchClose(_) => (Unavailable, Disposition::Retry(RetryHint::AfterBackoff)),
        Self::ProgramInspection(cause) => (from cause),
        Self::SelectedProgram(_) => (Unavailable),
        Self::MigrationRefused(cause) => (from cause),
        Self::Outbound(_) => (Unavailable),
    }
);
