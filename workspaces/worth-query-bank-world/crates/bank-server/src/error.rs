use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAuthenticationAdapterAdmissionDenial, WorthQueryAuthenticationDenial,
};
use worth_query_host::facade::admission::authentication_event::WorthQueryAuthenticationEventDenial;
use worth_query_host::facade::application_installation::{
    WorthQueryApplicationPreparationDenial, WorthQueryWorkflowRuntimeBindingDenial,
};
use worth_query_host::facade::declaration::application_program::ApplicationProgramValidationDenial;
use worth_query_host::facade::declaration::application_schema::ApplicationSchemaDeclarationDenial;
use worth_query_host::facade::domain::{
    WorthQueryApplicationOperationInstallationDenial,
    WorthQueryApplicationWorkflowInstallationDenial, WorthQueryInstallationAdmissionDenial,
    WorthQueryInstalledApplicationSchemaDenial, WorthQueryInstalledPackageIndexDenial,
    WorthQueryPortablePackageValidationDenial, WorthQueryPrincipalBindingInstallationDenial,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationPrincipalKeyDenial, WorthQueryPrincipalResolutionDenial,
    WorthQueryProductBranchAdmissionDenial,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BankWorldSeedDenial {
    PrincipalSetMismatch,
    ReservedRailPrincipal,
    GoverningInstitutionMismatch,
}

impl std::fmt::Display for BankWorldSeedDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::PrincipalSetMismatch => {
                "bank world seed does not map every and only snapshot principal"
            }
            Self::ReservedRailPrincipal => {
                "bank principal seed uses the reserved rail completion identity"
            }
            Self::GoverningInstitutionMismatch => {
                "bank world seed governing institution conflicts with the ledger's institutions"
            }
        })
    }
}

impl std::error::Error for BankWorldSeedDenial {}

#[derive(Debug)]
pub enum BankIdentityRuntimeBuildError {
    BootstrapAdvancement(
        worth_query_host::facade::application_contribution::WorthQueryAdvancementDenial,
    ),
    ApplicationProgramValidation(ApplicationProgramValidationDenial),
    ApplicationInstallation(Box<WorthQueryApplicationPreparationDenial>),
    SchemaDeclaration(Box<ApplicationSchemaDeclarationDenial>),
    PrincipalKey(WorthQueryApplicationPrincipalKeyDenial),
    PackageValidation(WorthQueryPortablePackageValidationDenial),
    PackageAdmission(WorthQueryInstallationAdmissionDenial),
    RuntimeInstallation(WorthQueryInstalledPackageIndexDenial),
    WorldSeed(BankWorldSeedDenial),
    InstalledSchema(WorthQueryInstalledApplicationSchemaDenial),
    InstalledOperation(WorthQueryApplicationOperationInstallationDenial),
    InstalledBinding(WorthQueryPrincipalBindingInstallationDenial),
    WorkflowInstallation(WorthQueryApplicationWorkflowInstallationDenial),
    WorkflowRuntimeBinding {
        binding: Box<crate::BankIdentityRuntimeWorkflowBinding>,
        denial: WorthQueryWorkflowRuntimeBindingDenial,
    },
    WorkflowAuthenticationInstallation(WorthQueryAuthenticationEventDenial),
}

impl std::fmt::Display for BankIdentityRuntimeBuildError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BootstrapAdvancement(error) => error.fmt(formatter),
            Self::ApplicationProgramValidation(error) => error.fmt(formatter),
            Self::ApplicationInstallation(error) => error.fmt(formatter),
            Self::SchemaDeclaration(error) => error.fmt(formatter),
            Self::PrincipalKey(error) => error.fmt(formatter),
            Self::PackageValidation(error) => error.fmt(formatter),
            Self::PackageAdmission(error) => error.fmt(formatter),
            Self::RuntimeInstallation(error) => error.fmt(formatter),
            Self::WorldSeed(error) => error.fmt(formatter),
            Self::InstalledSchema(error) => error.fmt(formatter),
            Self::InstalledOperation(error) => error.fmt(formatter),
            Self::InstalledBinding(error) => error.fmt(formatter),
            Self::WorkflowInstallation(error) => error.fmt(formatter),
            Self::WorkflowRuntimeBinding { denial, .. } => denial.fmt(formatter),
            Self::WorkflowAuthenticationInstallation(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for BankIdentityRuntimeBuildError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(match self {
            Self::BootstrapAdvancement(error) => error,
            Self::ApplicationProgramValidation(error) => error,
            Self::ApplicationInstallation(error) => error.as_ref(),
            Self::SchemaDeclaration(error) => error.as_ref(),
            Self::PrincipalKey(error) => error,
            Self::PackageValidation(error) => error,
            Self::PackageAdmission(error) => error,
            Self::RuntimeInstallation(error) => error,
            Self::WorldSeed(error) => error,
            Self::InstalledSchema(error) => error,
            Self::InstalledOperation(error) => error,
            Self::InstalledBinding(error) => error,
            Self::WorkflowInstallation(error) => error,
            Self::WorkflowRuntimeBinding { denial, .. } => denial,
            Self::WorkflowAuthenticationInstallation(error) => error,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BankAuthenticationBoundaryBuildError(pub WorthQueryAuthenticationAdapterAdmissionDenial);

impl std::fmt::Display for BankAuthenticationBoundaryBuildError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "bank authentication boundary: {}", self.0)
    }
}

impl std::error::Error for BankAuthenticationBoundaryBuildError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[derive(Debug)]
pub enum BankPrincipalAdmissionError {
    ExecutionRequest(
        worth_query_host::facade::application_contribution::WorthQueryAdvancementDenial,
    ),
    Authentication(WorthQueryAuthenticationDenial),
    ProductSelection(WorthQueryProductBranchAdmissionDenial),
    Resolution(WorthQueryPrincipalResolutionDenial),
}

impl std::fmt::Display for BankPrincipalAdmissionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ExecutionRequest(cause) => cause.fmt(formatter),
            Self::Authentication(error) => error.fmt(formatter),
            Self::ProductSelection(error) => error.fmt(formatter),
            Self::Resolution(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for BankPrincipalAdmissionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ExecutionRequest(_) => None,
            Self::Authentication(error) => Some(error),
            Self::ProductSelection(error) => Some(error),
            Self::Resolution(error) => Some(error),
        }
    }
}
