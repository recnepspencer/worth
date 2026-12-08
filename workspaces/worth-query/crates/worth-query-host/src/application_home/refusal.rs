//! Opening refusals keep the exact Query preparation and physical Home phase.
use super::runtime::DirectoryHome;
use super::ApplicationHomeDispatchJournalDenial;
use worth_query_declaration::facade::application_schema::ApplicationSchemaComposition;
use worth_query_execution::facade::{
    application_home_integration::*,
    application_installation::WorthQueryApplicationPreparationDenial,
    primary_graph::WorthQueryPrimaryGraphInstallationDenial,
};
use worth_store_application::*;

mod authorization_contract;
mod phase;
pub use phase::HomeOpenPhase;
mod physical;
mod retry_custody;
pub use retry_custody::HomeCustodyRetry;
mod query_custody;
mod user_summary;
pub use query_custody::{UnadmittedHomeQueryCustodyRefused, UnadmittedHomeQueryService};

/// Owning open refusal keeps the exact opening phase on the heap, so error
/// propagation does not reserve a full Native/World custody value on every frame.
pub struct WorthQueryApplicationHomeOpenRefused<Schema: ApplicationSchemaComposition, Program> {
    phase: Box<OpenFailure<Schema, Program>>,
    pub(super) funding: Option<Box<super::close_policy::HomeCloseFunding>>,
}

impl<Schema: ApplicationSchemaComposition, Program>
    WorthQueryApplicationHomeOpenRefused<Schema, Program>
{
    #[inline(never)]
    pub(in crate::application_home) fn from_phase(phase: OpenFailure<Schema, Program>) -> Self {
        Self {
            phase: Box::new(phase),
            funding: None,
        }
    }

    /// Inspect the refusal without extracting the unfinished Home or its authority.
    pub fn phase(&self) -> HomeOpenPhase<'_, Schema, Program> {
        HomeOpenPhase {
            failure: &self.phase,
        }
    }

    pub(super) fn opening_failure(&self) -> &OpenFailure<Schema, Program> {
        &self.phase
    }

    pub(super) fn into_opening_failure(self) -> Box<OpenFailure<Schema, Program>> {
        self.phase
    }
}

impl<Schema: ApplicationSchemaComposition, Program> From<OpenFailure<Schema, Program>>
    for WorthQueryApplicationHomeOpenRefused<Schema, Program>
{
    fn from(phase: OpenFailure<Schema, Program>) -> Self {
        Self::from_phase(phase)
    }
}

pub(super) enum OpenFailure<Schema: ApplicationSchemaComposition, Program> {
    TransitionProgrammeHandoff {
        query: PreparedExistingHomeSignalProgram<Schema, Program>,
        home: super::runtime::DirectoryHome,
        handoff: worth_store_application::ApplicationHomeProgrammeHandoffDenial,
    },

    Preparation(WorthQueryApplicationPreparationDenial),
    SecretCustody(super::SecretHomeOpenDenial),
    GlobalDefinition(super::opening::GlobalHomeOpenDenial),
    GlobalReadmission {
        query: worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime<Schema, Program>,
        home: DirectoryHome,
        cause: Box<super::opening::GlobalHomeOpenDenial>,
    },
    SignalProgramPreparation {
        home: PreparedQueryHomeSource,
        query: Box<QueryHomeSignalProgramPreparationRefused<Schema, Program>>,
    },
    Binding {
        query: PreparedHomeApplication<Schema, Program>,
        cause: worth_query_installation::facade::WorthQueryHomeBindingDenial,
    },
    Physical {
        query: PreparedHomeApplication<Schema, Program>,
        cause: ApplicationHomeOpenRefusal,
    },
    RelationalAttachment {
        query: PreparedHomeApplication<Schema, Program>,
        home: RelationalAttachmentRefused,
    },
    NativePreparation {
        query: PreparedHomeApplication<Schema, Program>,
        home: UnrecoveredApplicationHome,
        cause: ApplicationHomeNativeSchemaPreparationDenial,
    },
    NativeInstallation {
        query: QueryHomeNativeInstallationRefused<Schema, Program>,
        home: UnrecoveredApplicationHome,
    },
    NativeReadmission {
        query: PreparedHomeNativeMeaning<Schema, Program>,
        home: RelationalHomeReadmissionRefused,
    },
    QueryPublicationReadmissionRequired {
        query: PreparedHomeNativeMeaning<Schema, Program>,
        home: ApplicationHomeInitializationRefused,
    },
    NativeFinalizationInput {
        query: PreparedHomeNativeMeaning<Schema, Program>,
        home: UnsharedReadmittedApplicationHome,
        cause: ApplicationHomeOpenRefusal,
    },
    ExistingNativeFinalization {
        query: QueryExistingHomeNativeReadmissionRefused<Schema, Program>,
        home: UnsharedReadmittedApplicationHome,
    },
    ExistingBridgeDefinition {
        query: ReadmittedExistingHomeNativeMeaning<Schema, Program>,
        home: UnsharedReadmittedApplicationHome,
        cause: WorthQueryPrimaryGraphInstallationDenial,
    },
    ExistingWorldSourcePreparation {
        query: ReadmittedExistingHomeNativeMeaning<Schema, Program>,
        home: WorldHomeReadmissionRefused,
    },
    ExistingWorldReadmission {
        query: PreparedExistingHomeSignalProgram<Schema, Program>,
        _bindings: QueryHomeAuthoredBindings,
        home: WorldHomeReadmissionRefused,
    },
    ExistingComposition {
        query: PreparedExistingHomeSignalProgram<Schema, Program>,
        home: DirectoryHome,
        cause: ApplicationHomeQueryCompositionDenial,
    },
    ExistingSourceAttachment {
        query: QueryExistingHomeSourceAttachmentRefused<Schema, Program>,
        home: DirectoryHome,
    },
    ExistingCheckpointMaintenance {
        query: PreparedExistingHomeQueryRuntime<Schema, Program>,
        home: DirectoryHome,
        cause: ApplicationHomeCheckpointDenial,
    },
    ExistingWorldRoot {
        query: PreparedExistingHomeQueryRuntime<Schema, Program>,
        home: DirectoryHome,
        cause: ApplicationHomeQueryRootDenial,
    },
    ExistingQueryAttachment {
        query: QueryExistingHomeWorldAttachmentRefused<Schema, Program>,
        home: DirectoryHome,
    },
    NativeFinalization {
        query: QueryHomeNativeReadmissionRefused<Schema, Program>,
        home: UnsharedReadmittedApplicationHome,
    },
    BridgeDefinition {
        query: ReadmittedHomeNativeMeaning<Schema, Program>,
        home: UnsharedReadmittedApplicationHome,
        cause: WorthQueryPrimaryGraphInstallationDenial,
    },
    WorldSourcePreparation {
        query: ReadmittedHomeNativeMeaning<Schema, Program>,
        home: WorldHomeReadmissionRefused,
    },
    WorldReadmission {
        query: PreparedHomeSignalProgram<Schema, Program>,
        _bindings: QueryHomeAuthoredBindings,
        home: WorldHomeReadmissionRefused,
    },
    Composition {
        query: PreparedHomeSignalProgram<Schema, Program>,
        home: DirectoryHome,
        cause: ApplicationHomeQueryCompositionDenial,
    },
    SourceAttachment {
        query: QueryHomeSourceAttachmentRefused<Schema, Program>,
        home: DirectoryHome,
    },
    InitialState {
        query: PreparedHomeQueryRuntime<Schema, Program>,
        home: DirectoryHome,
        cause: QueryHomeInitialStateDenial,
    },
    SeedPublication {
        query: PreparedHomeQueryRuntime<Schema, Program>,
        home: DirectoryHome,
        cause: WorthQueryPrimaryGraphInstallationDenial,
    },
    CheckpointMaintenance {
        query: PreparedHomeQueryRuntime<Schema, Program>,
        home: DirectoryHome,
        cause: ApplicationHomeCheckpointDenial,
    },
    WorldRoot {
        query: PreparedHomeQueryRuntime<Schema, Program>,
        home: DirectoryHome,
        cause: ApplicationHomeQueryRootDenial,
    },
    QueryAttachment {
        query: QueryHomeWorldAttachmentRefused<Schema, Program>,
        home: DirectoryHome,
    },
    CustodyReadmission {
        query: UnadmittedHomeQueryService<Schema, Program>,
        home: DirectoryHome,
        cause: HomeCustodyReadmissionDenial,
    },
    OwnerAdmission {
        query: UnadmittedHomeQueryService<Schema, Program>,
        home: ApplicationHomeOwnerAdmissionRefused,
    },
    GestureRecovery {
        query: worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime<Schema, Program>,
        home: DirectoryHome,
        cause: Box<super::opening::GestureRecoveryDenial>,
    },
    HistoricalBranchReconciliation {
        query: worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime<Schema, Program>,
        home: DirectoryHome,
        cause: worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    },
}

#[derive(Debug)]
pub enum HomeCustodyReadmissionDenial {
    Query(QueryHomeCustodyReadmissionDenial),
    /// The Home refused Query's decoded dispatch prefix as its actual journal head.
    DispatchJournal(ApplicationHomeDispatchJournalDenial),
    /// The Home's recorded forks could not be read, so none of their branches
    /// could be governed.
    Forks(crate::application_home::HomeForkDenial),
    /// The Home's recorded reviews, promotions and branch audit could not be read.
    BranchCustody(crate::application_home::HomeBranchCustodyDenial),
    WorkspaceNavigationAudit(worth_runtime_world::facade::RuntimeWorldOwnerUnavailable),
    WorkspaceRedoInventory(
        worth_runtime_world::facade::RuntimeWorldServiceDenial<
            worth_runtime_world::facade::ProductBranchInventoryDenial,
        >,
    ),
    WorkspaceRedoProtection(worth_runtime_world::facade::RuntimeWorldReferenceDenial),
    WorkspaceRedoTarget(
        worth_runtime_world::facade::RuntimeWorldServiceDenial<
            worth_runtime_world::facade::CompositeMergeBaseDenial,
        >,
    ),
    ForkGovernanceAlreadyInstalled,
}

impl<Schema: ApplicationSchemaComposition, Program> std::fmt::Debug
    for WorthQueryApplicationHomeOpenRefused<Schema, Program>
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut tuple = f.debug_tuple("WorthQueryApplicationHomeOpenRefused");
        tuple.field(&self.detail());
        if let Some(operation) = self.missing_authorization_contract() {
            tuple.field(&format_args!("MissingAuthorizationContract({operation})"));
        }
        if let Some(cause) = self.phase.report_cause() {
            tuple.field(&cause);
        }
        tuple.finish()
    }
}

impl<Schema: ApplicationSchemaComposition, Program> std::fmt::Debug
    for OpenFailure<Schema, Program>
{
    /// The static summary alone hides which owner refused; developers see the
    /// typed cause, while reports and `Display` keep the redacted summary.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut tuple = f.debug_tuple("OpenFailure");
        tuple.field(&self.detail());
        if let Some(cause) = self.report_cause() {
            tuple.field(&cause);
        }
        tuple.finish()
    }
}

impl<Schema: ApplicationSchemaComposition, Program>
    WorthQueryApplicationHomeOpenRefused<Schema, Program>
{
    pub fn detail(&self) -> String {
        self.phase.detail()
    }
}

impl<Schema: ApplicationSchemaComposition, Program> OpenFailure<Schema, Program> {
    pub fn detail(&self) -> String {
        if let Self::SecretCustody(cause) = self {
            return cause.summary().to_owned();
        }
        self.report_cause()
            .map_or("The Home could not open.", |cause| {
                cause.diagnostic_summary()
            })
            .to_owned()
    }

    fn report_cause(&self) -> Option<&dyn worth_execution::report::Reportable> {
        match self {
            Self::Physical { cause, .. } | Self::NativeFinalizationInput { cause, .. } => {
                Some(cause)
            }
            Self::ExistingWorldRoot {
                cause: ApplicationHomeQueryRootDenial::Execution(cause),
                ..
            }
            | Self::WorldRoot {
                cause: ApplicationHomeQueryRootDenial::Execution(cause),
                ..
            } => Some(cause),
            Self::Preparation(cause) => Some(cause),
            Self::GlobalDefinition(cause) => Some(cause),
            Self::GlobalReadmission { cause, .. } => Some(cause.as_ref()),
            Self::SignalProgramPreparation { query, .. } => Some(query.reason()),
            Self::NativeInstallation { query, .. } => Some(query.reason()),
            Self::NativeReadmission { home, .. } => Some(home.reason()),
            Self::WorldSourcePreparation { home, .. }
            | Self::WorldReadmission { home, .. }
            | Self::ExistingWorldSourcePreparation { home, .. }
            | Self::ExistingWorldReadmission { home, .. } => Some(home.reason()),
            Self::NativeFinalization { query, .. } => Some(query.reason()),
            Self::ExistingNativeFinalization { query, .. } => Some(query.reason()),
            Self::InitialState { cause, .. } => Some(cause),
            Self::ExistingBridgeDefinition { cause, .. }
            | Self::BridgeDefinition { cause, .. }
            | Self::SeedPublication { cause, .. } => Some(cause),
            Self::CheckpointMaintenance { cause, .. }
            | Self::ExistingCheckpointMaintenance { cause, .. } => Some(cause),
            Self::HistoricalBranchReconciliation { cause, .. } => Some(cause),
            Self::GestureRecovery { cause, .. } => Some(cause.as_ref()),
            Self::CustodyReadmission { cause, .. } => Some(cause),
            _ => None,
        }
    }
}

worth_query_admission::query_denial_report!(
    impl [Schema: ApplicationSchemaComposition + 'static, Program: 'static]
    OpenFailure<Schema, Program>, denial => {
        use worth_query_admission::query_denial_description as describe;
        if let Some(cause) = denial.report_cause() {
            return worth_query_admission::integration::denial_report::DenialDescription::forward(cause);
        }
        match denial {
            Self::SecretCustody(super::SecretHomeOpenDenial::MissingKmsProvider) =>
                describe!("query.host.home.open.secret-provider", InvalidInput, "The schema declares secret fields and requires a key provider."),
            Self::SecretCustody(super::SecretHomeOpenDenial::EntropyUnavailable) =>
                describe!("query.host.home.open.secret-identity", Unavailable, "The memory Home could not acquire its secret custody identity."),
            Self::Binding { .. } =>
                describe!("query.host.home.open", InvalidInput, "The Home configuration could not be admitted."),
            _ => describe!("query.host.home.open", Unavailable, "The Home could not open."),
        }
    }
);

impl<Schema: ApplicationSchemaComposition + 'static, Program: 'static> std::error::Error
    for OpenFailure<Schema, Program>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.report_cause()
            .map(|cause| cause as &dyn std::error::Error)
    }
}

worth_query_admission::query_denial_report!(
    impl [Schema: ApplicationSchemaComposition + 'static, Program: 'static]
    WorthQueryApplicationHomeOpenRefused<Schema, Program>,
    "query.host.home.open", "The Home could not open.",
    match { Self { phase, .. } => (from phase.as_ref()) }
);

worth_query_admission::query_denial_report!(
    HomeCustodyReadmissionDenial, "query.host.home.custody_readmission", "The Home custody could not be readmitted.",
    match {
        Self::Query(cause) => (from cause),
        Self::DispatchJournal(_) => (Unavailable),
        Self::Forks(cause) => (from cause),
        Self::BranchCustody(cause) => (from cause),
        Self::WorkspaceNavigationAudit(_) => (Unavailable),
        Self::WorkspaceRedoInventory(cause) => (from cause),
        Self::WorkspaceRedoProtection(cause) => (from cause),
        Self::WorkspaceRedoTarget(cause) => (from cause),
        Self::ForkGovernanceAlreadyInstalled => (Conflict),
    }
);

#[cfg(test)]
mod tests;
