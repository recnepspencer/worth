use worth_query_host::facade::admission::authentication_event::WorthQueryAuthenticationEventDenial;
use worth_query_host::facade::application_entry::{
    WorthQueryApplicationOutputDemandDenial, WorthQueryApplicationRequestMutationDenial,
    WorthQueryApplicationRequestQueryDenial, WorthQueryWorkflowAdvancePreparationDenial,
    WorthQueryWorkflowAssessmentAcceptanceDenial,
    WorthQueryWorkflowAssessmentDemandPreparationDenial,
    WorthQueryWorkflowConditionAcceptanceDenial,
    WorthQueryWorkflowDefinitionPublicationPreparationDenial,
    WorthQueryWorkflowInstancePreparationDenial, WorthQueryWorkflowOperationBindingDenial,
    WorthQueryWorkflowOperationOwnerAcceptanceDenial,
    WorthQueryWorkflowOperationRecoveryPreparationDenial,
    WorthQueryWorkflowProposalPreparationDenial,
};
use worth_query_host::facade::domain::WorthQueryApplicationWorkflowInstallationDenial;

use crate::ApprovedBusinessPaymentDefinitionDenial;

#[derive(Debug)]
pub enum BankApprovedPaymentWorkflowError {
    Authentication(WorthQueryAuthenticationEventDenial),
    Definition(ApprovedBusinessPaymentDefinitionDenial),
    DefinitionBinding(WorthQueryApplicationWorkflowInstallationDenial),
    DefinitionPublication(Box<WorthQueryWorkflowDefinitionPublicationPreparationDenial>),
    InstanceStart(Box<WorthQueryWorkflowInstancePreparationDenial>),
    InstanceCancellation(Box<WorthQueryWorkflowInstancePreparationDenial>),
    InstanceMigration(Box<WorthQueryWorkflowInstancePreparationDenial>),
    Proposal(Box<WorthQueryWorkflowProposalPreparationDenial>),
    Advance(Box<WorthQueryWorkflowAdvancePreparationDenial>),
    AssessmentPreparation(WorthQueryWorkflowAssessmentDemandPreparationDenial),
    AssessmentDemand(Box<WorthQueryApplicationOutputDemandDenial>),
    AssessmentAcceptance(Box<WorthQueryWorkflowAssessmentAcceptanceDenial>),
    ConditionRead(Box<WorthQueryApplicationRequestQueryDenial>),
    ConditionAcceptance(Box<WorthQueryWorkflowConditionAcceptanceDenial>),
    OperationCapture(
        Box<
            worth_query_host::facade::application_entry::WorthQueryOperationInputCaptureRefusal<
                bank_domain::schema::BankSchema,
                bank_domain::schema::ApprovedBusinessPaymentApplyIntent,
            >,
        >,
    ),
    OperationConstruction(
        Box<worth_query_host::facade::application_entry::WorthQueryOperationConstructionDenial>,
    ),
    OperationBinding(WorthQueryWorkflowOperationBindingDenial),
    OperationMutation(Box<WorthQueryApplicationRequestMutationDenial>),
    OperationOwnerAcceptance(Box<WorthQueryWorkflowOperationOwnerAcceptanceDenial>),
    OperationRecoveryPreparation(Box<WorthQueryWorkflowOperationRecoveryPreparationDenial>),
}

impl BankApprovedPaymentWorkflowError {
    pub const fn authentication_denial(&self) -> Option<WorthQueryAuthenticationEventDenial> {
        match self {
            Self::Authentication(denial) => Some(*denial),
            _ => None,
        }
    }
}

impl std::fmt::Display for BankApprovedPaymentWorkflowError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Authentication(denial) => denial.fmt(formatter),
            Self::Definition(denial) => denial.fmt(formatter),
            Self::OperationCapture(owner) => owner.denial().fmt(formatter),
            Self::OperationConstruction(denial) => denial.fmt(formatter),
            Self::OperationBinding(denial) => denial.fmt(formatter),
            Self::DefinitionBinding(denial) => denial.fmt(formatter),
            Self::DefinitionPublication(denial) => denial.fmt(formatter),
            Self::InstanceStart(denial) => denial.fmt(formatter),
            Self::InstanceCancellation(denial) => denial.fmt(formatter),
            Self::InstanceMigration(denial) => denial.fmt(formatter),
            Self::Proposal(denial) => denial.fmt(formatter),
            Self::Advance(denial) => denial.fmt(formatter),
            Self::AssessmentPreparation(denial) => denial.fmt(formatter),
            Self::AssessmentDemand(denial) => denial.fmt(formatter),
            Self::AssessmentAcceptance(denial) => denial.fmt(formatter),
            Self::ConditionRead(denial) => denial.fmt(formatter),
            Self::ConditionAcceptance(denial) => denial.fmt(formatter),
            Self::OperationMutation(denial) => denial.fmt(formatter),
            Self::OperationOwnerAcceptance(denial) => denial.fmt(formatter),
            Self::OperationRecoveryPreparation(denial) => denial.fmt(formatter),
        }
    }
}

impl std::error::Error for BankApprovedPaymentWorkflowError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Authentication(denial) => Some(denial),
            Self::Definition(denial) => Some(denial),
            Self::OperationCapture(owner) => Some(owner.denial()),
            Self::OperationConstruction(_) => None,
            Self::OperationBinding(denial) => Some(denial),
            Self::DefinitionBinding(denial) => Some(denial),
            Self::DefinitionPublication(denial) => Some(denial.as_ref()),
            Self::InstanceStart(denial) => Some(denial.as_ref()),
            Self::InstanceCancellation(denial) => Some(denial.as_ref()),
            Self::InstanceMigration(denial) => Some(denial.as_ref()),
            Self::Proposal(denial) => Some(denial.as_ref()),
            Self::Advance(denial) => Some(denial.as_ref()),
            Self::AssessmentPreparation(denial) => Some(denial),
            Self::AssessmentDemand(denial) => Some(denial.as_ref()),
            Self::AssessmentAcceptance(denial) => Some(denial.as_ref()),
            Self::ConditionRead(denial) => Some(denial.as_ref()),
            Self::ConditionAcceptance(denial) => Some(denial.as_ref()),
            Self::OperationMutation(denial) => Some(denial.as_ref()),
            Self::OperationOwnerAcceptance(denial) => Some(denial.as_ref()),
            Self::OperationRecoveryPreparation(denial) => Some(denial.as_ref()),
        }
    }
}
