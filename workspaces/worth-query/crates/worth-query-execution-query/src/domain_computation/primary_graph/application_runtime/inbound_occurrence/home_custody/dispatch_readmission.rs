//! Original outstanding counts and recorded completed transport observations readmit together.
use super::*;
use crate::domain_computation::primary_graph::InstalledTransportCompletion;
use worth_query_execution_contracts::facade::QueryDispatchRecordedObservation;
use worth_query_execution_lineage::facade::primary_graph::provider::outstanding_dispatch::WorthQueryOutstandingInFlightDenial;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn readmit_dispatch_completion_custody(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        let originals = self
            .primary_provider
            .readmit_outstanding_dispatches(
                execution,
                &self.product_runtime.owner_ref().observation_port(),
                &self.product_runtime.owner_ref().inspection_port(),
                |owner| {
                    self.require_dispatched_environment(owner).ok()?;
                    let custody = self
                        .aftermath
                        .dispatch_journal
                        .custody(owner.record().correlation().digest());
                    let scoped = self
                        .product_runtime
                        .environment_of_relational(&owner.commit_reference().branch_id.0)
                        .is_some_and(|environment| {
                            environment.isolation().outbound()
                                == worth_foundational::facade::OutboundPosture::Scoped
                        });
                    if owner.record().inbound().is_none() {
                        return (scoped
                            && custody.is_some_and(|state| state.transport_unsettled()))
                        .then_some(true);
                    }
                    // A durable attempt may have crossed the transport before
                    // the journal could record its observation.
                    if scoped {
                        custody
                            .is_some_and(|state| state.contact_may_have_started())
                            .then_some(true)
                    } else {
                        Some(custody.is_some())
                    }
                },
            )
            .map_err(Denial::OwnerReadDenied)?;
        for owner in originals {
            let correlation = owner.record().correlation();
            if self.has_retained_installed_transport_completion(correlation) {
                continue;
            }
            if self
                .aftermath
                .dispatch_journal
                .custody(correlation.digest())
                .and_then(|c| c.observation())
                == Some(QueryDispatchRecordedObservation::Completed)
            {
                let lease = match self
                    .primary_provider
                    .begin_external_dispatch_in_flight(&owner)
                {
                    Ok(Some(lease)) => lease,
                    Ok(None) => return Err(Denial::OriginalDispatchHasNoInboundSupport),
                    Err(WorthQueryOutstandingInFlightDenial::CompletionPublicationPending) => {
                        continue
                    }
                    Err(_) => return Err(Denial::RetryBeforeAcceptance),
                };
                if owner
                    .record()
                    .inbound()
                    .is_some_and(|route| route.completion_operation().is_some())
                {
                    lease.await_atomic_completion();
                    continue;
                }
                let evidence = InstalledTransportCompletion::from_recorded_observation(
                    &self.aftermath.dispatch_journal,
                    self.authority_identity(),
                    owner.clone(),
                )
                .map_err(|_| Denial::UnsupportedOutbox)?;
                self.record_installed_transport_completion(evidence, lease)
                    .map_err(|_| Denial::RetryBeforeAcceptance)?;
            }
        }
        let driver = self
            .aftermath
            .dispatch_journal
            .begin_inbound_admission(execution)
            .map_err(|_| Denial::RetryBeforeAcceptance)?;
        self.synchronize_durable_inbound(&driver, execution)
    }
}
