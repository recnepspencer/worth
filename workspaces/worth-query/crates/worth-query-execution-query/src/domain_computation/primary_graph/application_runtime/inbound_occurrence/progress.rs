//! Owner-controlled continuation from one retained accepted occurrence.

use std::sync::Arc;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_installation::facade::ApplicationSchema;

use super::super::inbound_publication::progression::RetryCompletion;
use super::super::{WorthQueryInboundPublicationOutcome, WorthQueryPrimaryGraphApplicationRuntime};
use crate::domain_computation::application_aftermath::{
    WorthQueryAcceptedInboundOccurrence, WorthQueryInboundTerminalOwnerResult,
};
use {
    super::receive::WorthQueryInboundAdmissionDenial,
    worth_query_execution_contracts::facade::WorthQueryInboundReceiptPosture,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn progress_accepted_inbound_occurrence(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        accepted: Arc<WorthQueryAcceptedInboundOccurrence>,
        request: &WorthQueryRequestScope,
        outer: Option<&super::super::inbound_publication::atomic::InboundApplication>,
    ) -> Result<WorthQueryInboundReceiptPosture, WorthQueryInboundAdmissionDenial> {
        use worth_query_execution_contracts::facade::WorthQueryInboundReceiptPosture as Posture;
        let _retry = RetryCompletion(|| {
            self.runtime
                .inbound_custody
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .mark_publication_retryable(&accepted);
        });
        // Work already admitted before a concurrent revoke may finish its World attempt.
        if let Some(denial) = self.inbound_source_consumption_denial(accepted.operation()) {
            return Err(denial);
        }
        if self.runtime.dispatch_journal.is_durable() {
            use crate::domain_computation::application_aftermath::dispatch_journal::QueryInboundMessageKey;
            let driver = self
                .runtime
                .dispatch_journal
                .begin_inbound_admission(execution)
                .map_err(|_| WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable)?;
            if driver.is_rejected(&QueryInboundMessageKey::from_claims(accepted.claims())) {
                self.runtime
                    .inbound_custody
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .release_rejected_accepted(&accepted);
                return Ok(Posture::Rejected);
            }
        }
        let (outcome, pending) = self.publish_inbound_completion(
            execution,
            phase,
            Arc::clone(&accepted),
            request,
            outer,
        );
        match outcome {
            terminal @ (WorthQueryInboundPublicationOutcome::AtomicPerformed
            | WorthQueryInboundPublicationOutcome::AlreadyCompleted) => {
                let completion_world = match self
                    .runtime
                    .primary_provider
                    .lookup_completed_inbound(accepted.owner().record().correlation())
                {
                    Ok(Some(terminal))
                        if terminal.matches_effect(accepted.operation(), accepted.claims()) =>
                    {
                        self.runtime
                            .primary_provider
                            .release_recorded_terminal_dispatch_provenance(
                                accepted.owner(),
                                &terminal,
                            )
                            .map_err(|_| {
                                WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable
                            })?;
                        terminal.completion_world_commit().clone()
                    }
                    _ => {
                        return Err(WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable);
                    }
                };
                if let Err(denial) =
                    self.acknowledge_retained_inbound_terminal(execution, &accepted)
                {
                    return Err(denial);
                }
                self.runtime
                    .inbound_custody
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .release_accepted_after_external_terminal(&accepted, completion_world);
                Ok(match terminal {
                    WorthQueryInboundPublicationOutcome::AtomicPerformed => Posture::Performed,
                    _ => Posture::AlreadyCompleted,
                })
            }
            WorthQueryInboundPublicationOutcome::Performed(performed) => {
                let terminal = Arc::new(WorthQueryInboundTerminalOwnerResult::from_performed(
                    performed,
                ));
                let retained = self
                    .runtime
                    .inbound_custody
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .retain_terminal(&accepted, terminal);
                assert!(
                    retained,
                    "performed completion has exactly one owner custody slot"
                );
                if let Some(pending) = pending {
                    pending.handoff();
                }
                self.release_retained_inbound_terminal(execution, &accepted)?;
                Ok(Posture::Performed)
            }
            WorthQueryInboundPublicationOutcome::ProductUnpublished(unpublished) => {
                let retained = self
                    .runtime
                    .inbound_custody
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .retain_unpublished(&accepted, unpublished);
                assert!(
                    retained,
                    "unpublished completion has exactly one owner custody slot"
                );
                if let Some(pending) = pending {
                    pending.handoff();
                }
                Ok(Posture::AcceptedPending)
            }
            WorthQueryInboundPublicationOutcome::AtomicUnresolved(unresolved) => {
                let retained = self.runtime.inbound_custody.lock().unwrap_or_else(|p| p.into_inner())
                    .retain_recovery(&accepted,
                        crate::domain_computation::application_aftermath::WorthQueryInboundRecoveryState::AtomicUnresolved(
                            Arc::new(std::sync::Mutex::new(unresolved)),
                        ));
                assert!(
                    retained,
                    "unresolved completion has exactly one owner custody slot"
                );
                pending
                    .expect("unresolved completion owns the pending fence")
                    .handoff();
                Ok(Posture::AcceptedPending)
            }
            WorthQueryInboundPublicationOutcome::Denied(denial) => {
                self.runtime
                    .inbound_custody
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .mark_publication_retryable(&accepted);
                Err(denial.retry_denial())
            }
            WorthQueryInboundPublicationOutcome::Rejected => {
                let _pending = pending.expect("the rejection owns the completion fence");
                self.runtime
                    .dispatch_journal
                    .begin_inbound_admission(execution)
                    .and_then(|driver| driver.reject(&accepted, execution))
                    .map_err(|_| WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable)?;
                self.runtime
                    .inbound_custody
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .release_rejected_accepted(&accepted);
                Ok(Posture::Rejected)
            }
            WorthQueryInboundPublicationOutcome::NoEffect => {
                self.runtime
                    .inbound_custody
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .mark_publication_retryable(&accepted);
                Err(WorthQueryInboundAdmissionDenial::PublicationRetryRequired)
            }
        }
    }

    pub fn release_retained_inbound_terminal(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        accepted: &Arc<WorthQueryAcceptedInboundOccurrence>,
    ) -> Result<(), WorthQueryInboundAdmissionDenial> {
        let terminal = self
            .runtime
            .inbound_custody
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .terminal_for(accepted)
            .ok_or(WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable)?
            .0;
        if !terminal.settle_fresh_delivery() {
            return Err(WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable);
        }
        let mut custody = self
            .runtime
            .inbound_custody
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (terminal, pending) = custody
            .terminal_for(accepted)
            .ok_or(WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable)?;
        if pending {
            let world_protection = self
                .runtime
                .product_runtime
                .owner_ref()
                .history_custody_port()
                .protect_performed_publication(
                    terminal.publication().publication().commit().identity(),
                )
                .map_err(|_| WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable)?;
            self.runtime
                .primary_provider
                .release_terminal_dispatch_provenance(&terminal, world_protection)
                .map_err(|_| WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable)?;
            custody.mark_terminal_provenance_released(accepted);
        }
        drop(custody);
        self.acknowledge_retained_inbound_terminal(execution, accepted)?;
        self.runtime
            .inbound_custody
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .mark_terminal_acknowledgement_complete(accepted);
        Ok(())
    }

    pub fn acknowledge_retained_inbound_terminal(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        accepted: &Arc<WorthQueryAcceptedInboundOccurrence>,
    ) -> Result<(), WorthQueryInboundAdmissionDenial> {
        if self.runtime.dispatch_journal.is_durable() {
            use crate::domain_computation::application_aftermath::dispatch_journal::QueryInboundMessageKey;
            let canonical = self
                .runtime
                .primary_provider
                .lookup_completed_inbound(accepted.owner().record().correlation())
                .map_err(|_| WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable)?
                .ok_or(WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable)?;
            let driver = self
                .runtime
                .dispatch_journal
                .begin_inbound_admission(execution)
                .map_err(|_| WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable)?;
            driver
                .acknowledge(
                    QueryInboundMessageKey::from_claims(accepted.claims()),
                    &canonical,
                    execution,
                )
                .map_err(|_| WorthQueryInboundAdmissionDenial::TerminalCleanupUnavailable)?;
        }
        Ok(())
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        #[doc(hidden)]
        pub fn progress_accepted_inbound_occurrence_for_test(
            &self,
            execution: &worth_execution::ExecutionRequest<'_, '_>,
            phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
            accepted: Arc<WorthQueryAcceptedInboundOccurrence>,
            request: &WorthQueryRequestScope,
        ) -> Result<WorthQueryInboundReceiptPosture, WorthQueryInboundAdmissionDenial> {
            Self::progress_accepted_inbound_occurrence(
                self, execution, phase, accepted, request, None,
            )
        }
    }
}
