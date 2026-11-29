use crate::application_entry::WorthQueryApplicationRequestMutationDenial;
use worth_query_execution::publication_boundary::workflow_advance::WorkflowTransitionPreparationDenial;

/// The kind of a `WorthQueryWorkflowAdvancePreparationDenial`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryWorkflowAdvancePreparationDenialKind {
    RuntimeMismatch,
    RequestAdmission,
    TransitionPreparation,
    Authentication,
    AwaitingActor,
    BackActionUnavailable,
    TerminationActionUnavailable,
    ApprovalBodyRequired,
    ApprovalBodyUnavailable,
    ApprovalBody,
}

/// Why a workflow advance did not prepare. `RuntimeMismatch` means the workflow belongs to
/// another runtime.
#[derive(Debug)]
pub enum WorthQueryWorkflowAdvancePreparationDenial {
    ApprovalBodyRequired,
    ApprovalBodyUnavailable,
    ApprovalBody(
        worth_query_execution::publication_boundary::workflow_advance::WorkflowApprovalBodyDenial,
    ),
    /// No fresh business Back requirement was produced; preparation changed nothing.
    BackActionUnavailable,
    TerminationActionUnavailable,
    RuntimeMismatch,
    RequestAdmission(WorthQueryApplicationRequestMutationDenial),
    TransitionPreparation(WorkflowTransitionPreparationDenial),
    Authentication(
        worth_query_admission::facade::authentication_event::WorthQueryAuthenticationEventDenial,
    ),
    /// Observation-time readiness; no transition attempt was prepared.
    AwaitingActor(
        worth_query_execution::publication_boundary::workflow_advance::RequiredWorkflowActor,
    ),
}

impl WorthQueryWorkflowAdvancePreparationDenial {
    pub const fn kind(&self) -> WorthQueryWorkflowAdvancePreparationDenialKind {
        match self {
            Self::ApprovalBodyRequired => {
                WorthQueryWorkflowAdvancePreparationDenialKind::ApprovalBodyRequired
            }
            Self::ApprovalBodyUnavailable => {
                WorthQueryWorkflowAdvancePreparationDenialKind::ApprovalBodyUnavailable
            }
            Self::ApprovalBody(_) => WorthQueryWorkflowAdvancePreparationDenialKind::ApprovalBody,
            Self::TerminationActionUnavailable => {
                WorthQueryWorkflowAdvancePreparationDenialKind::TerminationActionUnavailable
            }
            Self::BackActionUnavailable => {
                WorthQueryWorkflowAdvancePreparationDenialKind::BackActionUnavailable
            }
            Self::RuntimeMismatch => {
                WorthQueryWorkflowAdvancePreparationDenialKind::RuntimeMismatch
            }
            Self::RequestAdmission(_) => {
                WorthQueryWorkflowAdvancePreparationDenialKind::RequestAdmission
            }
            Self::TransitionPreparation(_) => {
                WorthQueryWorkflowAdvancePreparationDenialKind::TransitionPreparation
            }
            Self::Authentication(_) => {
                WorthQueryWorkflowAdvancePreparationDenialKind::Authentication
            }
            Self::AwaitingActor(_) => WorthQueryWorkflowAdvancePreparationDenialKind::AwaitingActor,
        }
    }
}

#[cfg(test)]
#[path = "preparation_denial_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

worth_query_admission::query_denial_report!(
    WorthQueryWorkflowAdvancePreparationDenial, "query.workflow.advance", "The workflow advance could not be prepared.",
    match {
        Self::RequestAdmission(cause) => (from cause),
        Self::Authentication(cause) => (from cause),
        Self::RuntimeMismatch | Self::AwaitingActor(_) => (Authorization),
        Self::ApprovalBodyRequired | Self::ApprovalBodyUnavailable | Self::BackActionUnavailable | Self::TerminationActionUnavailable => (NotFound),
        Self::ApprovalBody(_) | Self::TransitionPreparation(_) => (InvalidInput),
    }
);
