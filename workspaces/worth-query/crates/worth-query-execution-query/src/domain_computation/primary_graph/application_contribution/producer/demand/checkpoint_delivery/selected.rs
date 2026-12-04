//! Reenter the real Published/Delivered checkpoint under the required meter.

use super::*;
use crate::domain_computation::primary_graph::application_output_demand::CheckpointFinishStop;
use crate::domain_computation::primary_graph::application_output_demand::PreparedSelectedCheckpointFinish;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;

fn finish_selected(
    finish: PreparedSelectedCheckpointFinish<'_>,
    claim: WorthQueryOutputClaimIdentity,
    checkpoint: Checkpoint,
    denial: Option<WorthQueryOutputDemandDenial>,
    returned: &mut Option<Checkpoint>,
) -> Result<WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial> {
    match finish.finish(claim, checkpoint, denial.as_ref()) {
        Ok(()) => match denial {
            Some(denial) => Err(denial),
            None => Ok(WorthQueryOutputDemandAdvance::Pending),
        },
        Err(CheckpointFinishStop::Restored(denial)) => Err(denial),
        Err(CheckpointFinishStop::Returned(denial, checkpoint)) => {
            assert!(returned.is_none(), "one selected checkpoint owner");
            *returned = Some(checkpoint);
            Err(denial)
        }
    }
}

pub fn check_request(request: &WorthQueryRequestScope) -> Result<(), WorthQueryOutputDemandDenial> {
    match request.interruption() {
        Some(WorthQueryRequestInterruption::Cancelled) => {
            Err(denial(WorthQueryOutputDemandDenialKind::Cancelled, ""))
        }
        Some(WorthQueryRequestInterruption::DeadlineExceeded) => {
            Err(denial(WorthQueryOutputDemandDenialKind::TimedOut, ""))
        }
        None => Ok(()),
    }
}

mod coordination;
