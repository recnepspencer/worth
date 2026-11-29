use worth_query_admission::facade::convergence_epoch::WorthQueryAdmittedConvergenceContract;
use worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority;

use super::super::super::super::admission::{
    workflow_rejection, WorthQueryWorkflowConvergenceAdmissionRejection,
};
use super::super::WorthQueryAdmittedWorkflowConvergenceEpoch;
use super::WorkflowAdmittedEpochAssociation;
use crate::domain_computation::{
    WorthQueryAdmittedWorkflowRun, WorthQueryExecutionBoundOperationAuthority,
    WorthQueryExecutionRuntime,
};

pub fn admit_epoch(
    runtime: &WorthQueryExecutionRuntime,
    operation: &WorthQueryExecutionBoundOperationAuthority,
    contract: WorthQueryAdmittedConvergenceContract,
    managed_run: WorthQueryAdmittedWorkflowRun,
    graph: WorthQueryInstalledGraphParticipationAuthority,
) -> Result<
    WorthQueryAdmittedWorkflowConvergenceEpoch,
    WorthQueryWorkflowConvergenceAdmissionRejection,
> {
    let admitted = super::super::super::admission::admit(
        runtime,
        operation,
        contract,
        graph,
        managed_run.identity(),
        managed_run.logical_run_identity(),
        "managed workflow run does not belong to the bound convergence operation",
        &|| managed_run.belongs_to_operation(operation),
    );
    let admitted = match admitted {
        Ok(admitted) => admitted,
        Err(refusal) => {
            return Err(workflow_rejection(
                refusal.kind,
                refusal.detail,
                refusal.counters,
                refusal.contract,
                managed_run,
                refusal.graph,
            ))
        }
    };
    Ok(WorthQueryAdmittedWorkflowConvergenceEpoch {
        association: WorkflowAdmittedEpochAssociation {
            core: admitted.core,
            managed_run,
            graph: admitted.graph,
            provider: admitted.provider,
        },
    })
}
