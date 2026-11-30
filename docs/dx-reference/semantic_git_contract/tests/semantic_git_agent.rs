//! Compiles the DX reference unchanged against the target signatures.

#[path = "../../semantic_git_agent.rs"]
mod semantic_git_agent;

use semantic_git_agent::{agent_and_approver_workflow, AppError, MyApp, WorkflowInputs};
use semantic_git_contract::{AuthContext, Home, Principal, Session};

type Workflow = fn(
    &Home<MyApp>,
    &Principal,
    &Session<'_, MyApp>,
    &AuthContext,
    &Session<'_, MyApp>,
    &Session<'_, MyApp>,
    WorkflowInputs,
) -> Result<(), AppError>;

/// The handles are uninhabited, so compiling the workflow is the whole test.
#[test]
fn reference_workflow_compiles_against_the_target_signatures() {
    let _workflow: Workflow = agent_and_approver_workflow;
}
