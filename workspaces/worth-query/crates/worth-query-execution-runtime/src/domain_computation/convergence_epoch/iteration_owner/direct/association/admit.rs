use worth_query_admission::facade::convergence_epoch::WorthQueryAdmittedConvergenceContract;
use worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority;

use super::super::super::super::admission::{
    direct_rejection, WorthQueryDirectConvergenceAdmissionRejection,
};
use super::super::WorthQueryAdmittedDirectConvergenceEpoch;
use super::DirectAdmittedEpochAssociation;
use crate::domain_computation::{
    WorthQueryAdmittedDirectRun, WorthQueryExecutionBoundOperationAuthority,
    WorthQueryExecutionRuntime,
};

pub fn admit_epoch(
    runtime: &WorthQueryExecutionRuntime,
    operation: &WorthQueryExecutionBoundOperationAuthority,
    contract: WorthQueryAdmittedConvergenceContract,
    managed_run: WorthQueryAdmittedDirectRun,
    graph: WorthQueryInstalledGraphParticipationAuthority,
) -> Result<WorthQueryAdmittedDirectConvergenceEpoch, WorthQueryDirectConvergenceAdmissionRejection>
{
    let admitted = super::super::super::admission::admit(
        runtime,
        operation,
        contract,
        graph,
        managed_run.identity(),
        managed_run.logical_run_identity(),
        "managed direct run does not belong to the bound convergence operation",
        &|| managed_run.belongs_to_operation(operation),
    );
    let admitted = match admitted {
        Ok(admitted) => admitted,
        Err(refusal) => {
            return Err(direct_rejection(
                refusal.kind,
                refusal.detail,
                refusal.counters,
                refusal.contract,
                managed_run,
                refusal.graph,
            ))
        }
    };
    Ok(WorthQueryAdmittedDirectConvergenceEpoch {
        association: DirectAdmittedEpochAssociation {
            core: admitted.core,
            managed_run,
            graph: admitted.graph,
            provider: admitted.provider,
        },
    })
}
