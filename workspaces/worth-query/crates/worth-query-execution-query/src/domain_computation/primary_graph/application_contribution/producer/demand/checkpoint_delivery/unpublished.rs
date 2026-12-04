//! A stack loan restores original publication custody on refusal or unwinding.
use super::*;
use crate::domain_computation::primary_graph::application_contribution::producer::{
    execution::unpublished::{PendingProducerPublication, RecoveredProducerPublication},
};
use crate::domain_computation::primary_graph::application_installation::WorthQueryRecoveredProgramOutputSource;

/// The finish callback only moves the actual checkpoint under its registry
/// claim. It contains no authored code and never outlives this invocation.
struct PublicationLoan<Finish>
where
    Finish: FnOnce(Checkpoint) -> Result<(), WorthQueryOutputDemandDenial>,
{
    checkpoint: Option<Checkpoint>,
    finish: Option<Finish>,
    retired_owner: Option<
        Box<dyn worth_query_execution_lineage::facade::ports::PendingProducerPublicationPort>,
    >,
    observation: Option<worth_runtime_world::facade::ProductBranchObservation>,
    retired_carrier: Option<WorthQueryRecoveredProgramOutputSource>,
}
impl<Finish> PublicationLoan<Finish>
where
    Finish: FnOnce(Checkpoint) -> Result<(), WorthQueryOutputDemandDenial>,
{
    fn new(checkpoint: Checkpoint, finish: Finish) -> Self {
        Self {
            checkpoint: Some(checkpoint),
            finish: Some(finish),
            retired_owner: None,
            observation: None,
            retired_carrier: None,
        }
    }
    fn owner(&mut self) -> Option<&mut PendingProducerPublication> {
        let Some(Checkpoint::PublicationPending { owner, .. }) = self.checkpoint.as_mut() else {
            return None;
        };
        owner
            .as_any_mut()
            .downcast_mut::<PendingProducerPublication>()
    }
    fn performed(&mut self, performed: RecoveredProducerPublication) {
        let Some(Checkpoint::PublicationPending {
            owner,
            ready_backing,
        }) = self.checkpoint.take()
        else {
            unreachable!("one pending checkpoint owns its prepaid completion")
        };
        let RecoveredProducerPublication {
            receipt,
            change,
            observation,
            retired_carrier,
            original,
        } = performed;
        self.retired_owner = Some(owner);
        self.observation = Some(observation);
        self.retired_carrier = Some(retired_carrier);
        self.checkpoint = Some(Checkpoint::RecoveredPublished {
            publication: receipt,
            delivery: Delivery::Change(change),
            ready_backing: ready_backing.bind_original_producing_publication(original),
        });
    }
    fn finish(mut self) -> Result<(), WorthQueryOutputDemandDenial> {
        let checkpoint = self
            .checkpoint
            .take()
            .expect("one original checkpoint handoff");
        let finish = self.finish.take().expect("one original registry claim");
        finish(checkpoint)
    }
}
impl<Finish> Drop for PublicationLoan<Finish>
where
    Finish: FnOnce(Checkpoint) -> Result<(), WorthQueryOutputDemandDenial>,
{
    fn drop(&mut self) {
        if let Some(checkpoint) = self.checkpoint.take()
            && let Some(finish) = self.finish.take()
        {
            let _ = finish(checkpoint);
        }
        // Fields retire after this restoration and outside all registry guards.
    }
}

mod coordination;
