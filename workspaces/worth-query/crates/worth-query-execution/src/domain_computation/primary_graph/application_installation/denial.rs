use super::super::WorthQueryPrimaryGraphInstallationDenial;
use worth_query_installation::facade::{
    WorthQueryInstallationAdmissionDenial, WorthQueryInstalledApplicationSchemaDenial,
    WorthQueryInstalledPackageIndexDenial, WorthQueryPortablePackageValidationDenial,
};

/// The exact phase that prevented an application from being published.
#[derive(Debug)]
pub enum WorthQueryApplicationPreparationDenial {
    Package(WorthQueryPortablePackageValidationDenial),
    Admission(WorthQueryInstallationAdmissionDenial),
    Runtime(WorthQueryInstalledPackageIndexDenial),
    Schema(WorthQueryInstalledApplicationSchemaDenial),
    Contributions(WorthQueryPrimaryGraphInstallationDenial),
    Graph(WorthQueryPrimaryGraphInstallationDenial),
    InitialState(WorthQueryPrimaryGraphInstallationDenial),
    Publication(WorthQueryPrimaryGraphInstallationDenial),
    ConditionalPublication(
        super::super::conditional_operation::WorthQueryConditionalRuntimeInstallationDenial,
    ),
    Program(worth_query_installation::facade::WorthQueryApplicationProgramInstallationDenial),
    ConditionalProgramMismatch,
    WorkflowAuthorityRequiresProgram,
    /// Program support was admitted for this installation, but the installed
    /// initial program never reached the runtime that was to carry it.
    ProgramAdmissionIncomplete,
}

worth_query_admission::query_denial_report!(
    WorthQueryApplicationPreparationDenial, "query.application.preparation",
    "The application could not be prepared.",
    match {
        Self::Contributions(cause) | Self::Graph(cause) | Self::InitialState(cause) |
        Self::Publication(cause) => (from cause),
        Self::ConditionalPublication(cause) => (from cause),
        Self::Package(cause) => (InvalidInput; cause),
        Self::Schema(cause) => (InvalidInput; cause),
        Self::Program(cause) => (InvalidInput; cause),
        Self::Admission(_) | Self::WorkflowAuthorityRequiresProgram => (Authorization),
        Self::Runtime(_) | Self::ProgramAdmissionIncomplete => (Defect),
        Self::ConditionalProgramMismatch => (InvalidInput),
    }
);
