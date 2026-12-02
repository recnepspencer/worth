//! `docs/dx-reference/semantic_git_agent.rs` compiles unchanged against the
//! shipped Decl and Host facades, and its bounds admit a real program.
#[path = "../../../../../../../docs/dx-reference/semantic_git_agent.rs"]
mod semantic_git_agent;

use semantic_git_agent::{agent_and_approver_workflow, AppError, WorkflowInputs};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal as Principal;

use super::program::StockProgram;
use super::schema::StockSchema;
use super::Session;

type Redline = fn(&Session<'_>) -> Result<(), AppError>;
type Workflow = fn(
    &Principal<StockSchema>,
    &Session<'_>,
    &Session<'_>,
    &Session<'_>,
    Redline,
    WorkflowInputs<StockProgram, StockProgram>,
) -> Result<(), AppError>;

#[test]
fn the_semantic_git_reference_workflow_instantiates_for_a_real_program() {
    let _workflow: Workflow = agent_and_approver_workflow::<StockProgram, StockProgram, Redline>;
    let _refused = AppError::Edit(String::new());
}
