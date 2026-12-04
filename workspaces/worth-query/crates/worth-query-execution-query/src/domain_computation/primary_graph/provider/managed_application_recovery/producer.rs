use super::*;
use crate::domain_computation::primary_graph::application_installation::WorthQueryRecoveredProgramOutputSource;

pub struct ProducerRecoveryCustody {
    pub facts: std::sync::Arc<crate::domain_computation::primary_graph::application_output_demand::RecoveredProducerOutputFacts>,
    pub carrier: Option<WorthQueryRecoveredProgramOutputSource>,
    pub binding: WorthQueryApplicationIdempotencyBinding,
    pub cleanup: Option<WorthQueryProductUnpublishedRecovery>,
}

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    pub fn recover_original_producer_publication<Operation, Input, Scope>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        recovery: &WorthQueryProductUnpublishedRecovery,
        admission: &WorthQueryAdmittedApplicationOperation<S, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        retain: &mut dyn FnMut(ProducerRecoveryCustody),
    ) -> Result<
        WorthQueryManagedApplicationRecoveryOutcome,
        WorthQueryManagedApplicationRecoveryDenial,
    >
    where
        Input: Clone + Send + Sync + 'static,
    {
        // Provenance is not permission. The same engine still validates fresh
        // authority and matches the actual retained attempt's full binding.
        if idempotency.producing_implementation().is_none() {
            return Err(WorthQueryManagedApplicationRecoveryDenial::ForeignAdmission);
        }
        self.recover_admitted_unpublished_application_delivery(
            phase,
            recovery,
            admission,
            idempotency,
            RecoveredPublicationDelivery::Producer(retain),
        )
        .map(|(outcome, _)| outcome)
    }
}

/// A fresh recovery caller funds this fixed shared handoff after authorization,
/// before either owner settlement or World movement. Every payload backing is
/// already shared; the authenticated descriptor stays with the later keyed read.
pub fn reserve_original_output(
    request: &worth_execution::ExecutionRequest<'_, '_>,
    delivery: &RecoveredPublicationDelivery<'_>,
) -> Result<
    Option<Option<worth_execution::ExecutionMemoryReservation>>,
    WorthQueryManagedApplicationRecoveryDenial,
> {
    match delivery {
        RecoveredPublicationDelivery::Ordinary
        | RecoveredPublicationDelivery::OwningSource
        | RecoveredPublicationDelivery::ProgramSource => Ok(None),
        RecoveredPublicationDelivery::Producer(_) => {
            use crate::domain_computation::primary_graph::application_output_demand::RecoveredProducerOutputFacts;
            let layout =
                worth_foundational::allocation_layout::arc_layout(std::alloc::Layout::new::<
                    RecoveredProducerOutputFacts,
                >())
                .expect("fixed recovered producer evidence layout");
            request
                .reserve_retained_memory(layout.size() as u64)
                .map(Some)
                .map_err(|cause| {
                    WorthQueryManagedApplicationRecoveryDenial::ExecutionDenied(advancement_denial(
                        cause,
                    ))
                })
        }
    }
}
