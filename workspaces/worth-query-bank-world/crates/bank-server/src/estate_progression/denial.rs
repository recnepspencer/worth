//! Public Bank denial surface for estate progression.

mod lifecycle_projection;
mod operation_projection;

pub use lifecycle_projection::BankEstateLifecycleProjectionDenial;
pub use operation_projection::BankEstateOperationProjectionDenial;
pub use worth_query_host::facade::primary_graph::{
    WorthQueryRecoveryHandleDenial, WorthQueryRecoveryHandleDenialKind,
};

use worth_query_host::facade::domain::{
    WorthQueryApplicationCapabilityInstallationDenial,
    WorthQueryApplicationOperationInstallationDenial, WorthQueryPrincipalBindingInstallationDenial,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationAttemptDenial, WorthQueryApplicationCommitDenial,
    WorthQueryApplicationIdempotencyResolutionDenial, WorthQueryInvariantDecisionPlanDenial,
    WorthQueryOperationAuthorizationDenial, WorthQueryOperationProjectionDenial,
    WorthQueryPrincipalResolutionDenial,
};

use super::{BankCapabilityDelegationProjectionDenial, BankCapabilityRevocationProjectionDenial};

#[derive(Debug)]
pub enum BankEstateProgressionDenial {
    ProgramAction(Box<WorthQueryApplicationCommitDenial>),
    ProgramMismatch,
    PrincipalBindingInstallation(WorthQueryPrincipalBindingInstallationDenial),
    IdentityEncoding(
        worth_query_host::facade::declaration::application_schema::ApplicationValueEncodeDenial,
    ),
    MutationIdentityEncoding(
        worth_query_host::facade::declaration::application_operation::ApplicationMutationIdentityDenial,
    ),
    PrincipalResolution(WorthQueryPrincipalResolutionDenial),
    ApplicationEntry(
        Box<worth_query_host::facade::application_entry::WorthQueryApplicationRequestMutationDenial>,
    ),
    ProductSelection(worth_query_host::facade::product::WorthQueryProductBranchAdmissionDenial),
    CapabilityInstallation(crate::WorthQueryApplicationCapabilityInstallationDenialKind),
    OperationInstallation(WorthQueryApplicationOperationInstallationDenial),
    Authorization(crate::BankAuthorizationDenial),
    ApprovalAuthorization(crate::BankAuthorizationDenial),
    CloseAuthorization(crate::BankAuthorizationDenial),
    ReviewAuthorization(crate::BankAuthorizationDenial),
    CommandInput(&'static str),
    IdempotencyIntentDrift,
    Projection(BankEstateOperationProjectionDenial),
    DecisionProjection(WorthQueryInvariantDecisionPlanDenial),
    Proposal(bank_domain::proposals::BankProposalDenial),
    CapabilityDelegationProjection(BankCapabilityDelegationProjectionDenial),
    CapabilityRevocationProjection(BankCapabilityRevocationProjectionDenial),
    Idempotency(Box<WorthQueryApplicationIdempotencyResolutionDenial>),
    LifecycleProjection(BankEstateLifecycleProjectionDenial),
    Attempt(Box<WorthQueryApplicationAttemptDenial>),
    Recovery(WorthQueryRecoveryHandleDenial),
    RecoveryTransition(Box<crate::BankRecoveryTransitionDenial>),
}

impl std::fmt::Display for BankEstateProgressionDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProgramAction(_) => {
                formatter.write_str("The program action could not be resolved.")
            }
            Self::ProgramMismatch => formatter.write_str("application-program-mismatch"),
            Self::PrincipalBindingInstallation(_) => {
                formatter.write_str("The principal binding could not be installed.")
            }
            Self::IdentityEncoding(_) => formatter.write_str("The identity could not be encoded."),
            Self::MutationIdentityEncoding(_) => {
                formatter.write_str("The mutation identity could not be encoded.")
            }
            Self::PrincipalResolution(denial) => denial.fmt(formatter),
            Self::ProductSelection(denial) => denial.fmt(formatter),
            Self::ApplicationEntry(denial) => denial.fmt(formatter),
            Self::CapabilityInstallation(_) => {
                formatter.write_str("capability-installation-denied")
            }
            Self::OperationInstallation(_) => {
                formatter.write_str("The operation could not be installed.")
            }
            Self::Authorization(denial)
            | Self::ApprovalAuthorization(denial)
            | Self::CloseAuthorization(denial)
            | Self::ReviewAuthorization(denial) => formatter.write_str(denial.code()),
            Self::CommandInput(_) => formatter.write_str("The estate lifecycle input is invalid."),
            Self::IdempotencyIntentDrift => formatter.write_str("idempotency-intent-drift"),
            Self::Projection(_) => formatter.write_str("operation-projection-denied"),
            Self::DecisionProjection(_) => formatter.write_str("decision-projection-denied"),
            Self::Proposal(denial) => denial.fmt(formatter),
            Self::CapabilityDelegationProjection(denial) => denial.fmt(formatter),
            Self::CapabilityRevocationProjection(denial) => denial.fmt(formatter),
            Self::Idempotency(_) => formatter.write_str("idempotency-resolution-denied"),
            Self::LifecycleProjection(denial) => denial.fmt(formatter),
            Self::Attempt(denial) => denial.fmt(formatter),
            Self::Recovery(denial) => denial.fmt(formatter),
            Self::RecoveryTransition(_) => {
                formatter.write_str("The recovery transition was refused.")
            }
        }
    }
}

impl BankEstateProgressionDenial {
    pub(crate) const fn from_product_selection(
        denial: worth_query_host::facade::product::WorthQueryProductBranchAdmissionDenial,
    ) -> Self {
        Self::ProductSelection(denial)
    }

    pub(crate) fn from_capability_installation(
        denial: WorthQueryApplicationCapabilityInstallationDenial,
    ) -> Self {
        Self::CapabilityInstallation(denial.kind())
    }

    pub(crate) fn from_operation_installation(
        denial: WorthQueryApplicationOperationInstallationDenial,
    ) -> Self {
        Self::OperationInstallation(denial)
    }

    pub(crate) fn from_authorization(denial: WorthQueryOperationAuthorizationDenial) -> Self {
        Self::Authorization(crate::BankAuthorizationDenial::from_query(denial))
    }

    pub(crate) fn from_projection(denial: WorthQueryOperationProjectionDenial) -> Self {
        Self::Projection(operation_projection::from_query(denial))
    }

    pub(crate) fn from_decision_projection(denial: WorthQueryInvariantDecisionPlanDenial) -> Self {
        Self::DecisionProjection(denial)
    }

    pub(crate) fn from_idempotency(
        denial: WorthQueryApplicationIdempotencyResolutionDenial,
    ) -> Self {
        Self::Idempotency(Box::new(denial))
    }

    pub(crate) fn from_mutation_identity(
        denial: worth_query_host::facade::declaration::application_operation::ApplicationMutationIdentityDenial,
    ) -> Self {
        Self::MutationIdentityEncoding(denial)
    }

    pub(crate) fn from_attempt(denial: WorthQueryApplicationAttemptDenial) -> Self {
        Self::Attempt(Box::new(denial))
    }

    pub(crate) fn from_recovery(denial: WorthQueryRecoveryHandleDenial) -> Self {
        Self::Recovery(denial)
    }
}

impl From<WorthQueryApplicationAttemptDenial> for BankEstateProgressionDenial {
    fn from(denial: WorthQueryApplicationAttemptDenial) -> Self {
        Self::Attempt(Box::new(denial))
    }
}

impl std::error::Error for BankEstateProgressionDenial {}

impl BankEstateProgressionDenial {
    pub(crate) fn from_recovery_transition(
        denial: worth_query_host::facade::primary_graph::WorthQueryRecoveryTransitionDenial,
    ) -> Self {
        Self::RecoveryTransition(Box::new(crate::BankRecoveryTransitionDenial::from_query(
            denial,
        )))
    }
}
