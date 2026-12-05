use worth_query_declaration::facade::application_program::ApplicationWorkflowSpec;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledWorkflowDefinitionContract,
};

use crate::basis::{WorthQueryProductBranch, WorthQueryProductBranchReadIdentity};
use crate::domain_computation::primary_graph::WorthQueryOperationProjectionDenial;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

/// Owner-bound definition contract for one exact selected branch occurrence.
///
/// This is deliberately not the public prepared publication. It only carries
/// the selected-program and branch affinity needed by the application-attempt
/// owner to prepare the real governed mutation.
pub struct BoundWorkflowDefinitionContract<Schema, Spec>
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    pub contract: WorthQueryInstalledWorkflowDefinitionContract<Schema, Spec>,
    pub branch: WorthQueryProductBranch,
    pub occurrence: WorthQueryProductBranchReadIdentity,
}

impl<Schema, Spec> BoundWorkflowDefinitionContract<Schema, Spec>
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    pub fn belongs_to_branch(&self, branch: WorthQueryProductBranch) -> bool {
        self.branch == branch
    }

    pub fn belongs_to_occurrence(
        &self,
        occurrence: &crate::basis::WorthQueryProductBranchLease,
    ) -> bool {
        self.occurrence
            == WorthQueryProductBranchReadIdentity::from_observation(occurrence.observation())
    }
}

/// Why a workflow definition request could not bind to the branch's program: the installed
/// spec belongs to another schema, the adopted program could not be inspected, or the
/// branch runs another program revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowDefinitionBindingDenial {
    ForeignSchema,
    SelectedProgramUnavailable,
    ProgramRevisionChanged,
}

impl std::fmt::Display for WorkflowDefinitionBindingDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ForeignSchema => "workflow definition belongs to another schema",
            Self::SelectedProgramUnavailable => "selected workflow program unavailable",
            Self::ProgramRevisionChanged => "workflow program revision changed",
        })
    }
}

impl std::error::Error for WorkflowDefinitionBindingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

/// Why a workflow definition publication or retirement did not prepare.
#[derive(Debug)]
pub enum WorkflowDefinitionPreparationDenial {
    DurableStateAdmission(crate::domain_computation::execution_runtime::product_world::WorthQueryDurableStateAdmissionDenial),
    ProductSelection(crate::basis::WorthQueryProductBranchAdmissionDenial),
    Binding(WorkflowDefinitionBindingDenial),
    Projection(WorthQueryOperationProjectionDenial),
    Attempt(WorthQueryApplicationAttemptDenial),
}

impl std::fmt::Display for WorkflowDefinitionPreparationDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DurableStateAdmission(denial) => denial.fmt(formatter),
            Self::ProductSelection(denial) => {
                write!(formatter, "workflow product selection: {denial:?}")
            }
            Self::Binding(denial) => write!(formatter, "workflow definition binding: {denial:?}"),
            Self::Projection(denial) => denial.fmt(formatter),
            Self::Attempt(denial) => denial.fmt(formatter),
        }
    }
}

impl std::error::Error for WorkflowDefinitionPreparationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::DurableStateAdmission(cause) => Some(cause),
            Self::ProductSelection(cause) => Some(cause),
            Self::Binding(cause) => Some(cause),
            Self::Projection(cause) => Some(cause),
            Self::Attempt(cause) => Some(cause),
            _ => None,
        }
    }
}
