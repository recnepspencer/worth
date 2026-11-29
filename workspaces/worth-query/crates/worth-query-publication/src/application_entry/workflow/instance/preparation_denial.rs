use super::*;

/// The phase that prevented a workflow instance request from preparing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryWorkflowInstancePreparationDenialKind {
    RuntimeMismatch,
    RequestAdmission,
    InstancePreparation,
}

/// Why an instance lifecycle request (a start, migration, fork continuation
/// or cancellation) did not prepare.
#[derive(Debug)]
pub enum WorthQueryWorkflowInstancePreparationDenial {
    RuntimeMismatch,
    RequestAdmission(WorthQueryApplicationRequestMutationDenial),
    InstancePreparation(WorkflowInstancePreparationDenial),
}

impl WorthQueryWorkflowInstancePreparationDenial {
    pub const fn kind(&self) -> WorthQueryWorkflowInstancePreparationDenialKind {
        match self {
            Self::RuntimeMismatch => {
                WorthQueryWorkflowInstancePreparationDenialKind::RuntimeMismatch
            }
            Self::RequestAdmission(_) => {
                WorthQueryWorkflowInstancePreparationDenialKind::RequestAdmission
            }
            Self::InstancePreparation(_) => {
                WorthQueryWorkflowInstancePreparationDenialKind::InstancePreparation
            }
        }
    }
}

#[cfg(test)]
#[path = "preparation_denial_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

worth_query_admission::query_denial_report!(
    WorthQueryWorkflowInstancePreparationDenial, "query.workflow.instance", "The workflow instance could not be prepared.",
    match {
        Self::RequestAdmission(cause) => (from cause),
        Self::RuntimeMismatch => (Authorization),
        Self::InstancePreparation(cause) => (InvalidInput; cause),
    }
);
