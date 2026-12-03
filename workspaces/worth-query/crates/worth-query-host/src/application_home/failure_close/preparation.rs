//! Exact Query preparations retained while the same World refuses close.
use super::*;
pub(super) enum WorldQueryPreparation<Schema: ApplicationSchemaComposition, Program> {
    TransitionComposition {
        _query: ReadmittedExistingHomeNativeMeaning<Schema, Program>,
        _cause: ApplicationHomeQueryCompositionDenial,
    },
    TransitionSignal {
        _query: Box<QueryHomeSignalProgramPreparationRefused<Schema, Program>>,
    },
    TransitionProgramme {
        _query: PreparedExistingHomeSignalProgram<Schema, Program>,
        _handoff: ApplicationHomeProgrammeHandoffRefused,
        _bindings: QueryHomeAuthoredBindings,
    },
    ExistingComposition {
        _query: PreparedExistingHomeSignalProgram<Schema, Program>,
        _cause: ApplicationHomeQueryCompositionDenial,
    },
    ExistingSource(QueryExistingHomeSourceAttachmentRefused<Schema, Program>),
    ExistingMaintenance {
        _query: PreparedExistingHomeQueryRuntime<Schema, Program>,
        _cause: ApplicationHomeCheckpointDenial,
    },
    ExistingRoot {
        _query: PreparedExistingHomeQueryRuntime<Schema, Program>,
        _cause: ApplicationHomeQueryRootDenial,
    },
    ExistingAttachment(QueryExistingHomeWorldAttachmentRefused<Schema, Program>),
    Composition {
        _query: PreparedHomeSignalProgram<Schema, Program>,
        _cause: ApplicationHomeQueryCompositionDenial,
    },
    Source(QueryHomeSourceAttachmentRefused<Schema, Program>),
    Bootstrap {
        _query: PreparedHomeQueryRuntime<Schema, Program>,
        _cause: BootstrapFailure,
    },
    Attachment(QueryHomeWorldAttachmentRefused<Schema, Program>),
    Custody {
        _query: super::super::UnadmittedHomeQueryService<Schema, Program>,
        _cause: HomeCustodyReadmissionDenial,
    },
    OwnerAdmission {
        _query: super::super::UnadmittedHomeQueryService<Schema, Program>,
        _cause: ApplicationHomeOwnerAdmissionDenial,
    },
    GestureRecovery {
        _query: worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime<Schema, Program>,
        _cause: Box<super::super::opening::GestureRecoveryDenial>,
    },
    HistoricalBranchReconciliation {
        _query: worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime<Schema, Program>,
        _cause: worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    },
}
pub(super) enum BootstrapFailure {
    InitialState(QueryHomeInitialStateDenial),
    Seed(WorthQueryPrimaryGraphInstallationDenial),
    Root(ApplicationHomeQueryRootDenial),
    Maintenance(ApplicationHomeCheckpointDenial),
}
impl BootstrapFailure {
    pub(super) fn detail(&self) -> String {
        match self {
            Self::Seed(cause) => cause.to_string(),
            _ => "Home opening preparation refused.".to_owned(),
        }
    }
}
impl<Schema: ApplicationSchemaComposition, Program> WorldQueryPreparation<Schema, Program> {
    pub(super) fn detail(&self) -> String {
        match self {
            Self::ExistingSource(query) => query.reason().to_string(),
            Self::ExistingAttachment(query) => query.detail(),
            Self::Source(query) => query.reason().to_string(),
            Self::Bootstrap { _cause, .. } => _cause.detail(),
            Self::Attachment(query) => query.detail(),
            _ => "The Home opening remains unprepared.".to_owned(),
        }
    }
}
