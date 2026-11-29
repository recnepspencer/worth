//! Bounded host-requested turnover of settled inbound terminal custody.

use std::num::NonZeroUsize;
use worth_query_execution_attempt::facade::ports::InboundAdmissionDenialInternalPort as _;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;

use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityValidityTimeline;

use super::receive::WorthQueryInboundAdmissionDenial as Denial;
use super::{WorthQueryInboundVerifierHandle, WorthQueryPrimaryGraphApplicationRuntime};
use crate::domain_computation::application_aftermath::WorthQueryInboundCleanupReport;

impl<Schema: worth_query_installation::facade::ApplicationSchema>
    WorthQueryPrimaryGraphApplicationRuntime<Schema>
{
    pub fn retained_accepted_for_cleanup_test(
        &self,
        correlation: &crate::domain_computation::application_aftermath::ExternalEffectCorrelationIdentity,
    ) -> Option<
        std::sync::Arc<
            crate::domain_computation::application_aftermath::WorthQueryAcceptedInboundOccurrence,
        >,
    > {
        self.runtime
            .inbound_custody
            .lock()
            .unwrap()
            .accepted_by_correlation(correlation)
    }

    pub fn stale_publication_claim_for_cleanup_test(
        &self,
        accepted: &std::sync::Arc<
            crate::domain_computation::application_aftermath::WorthQueryAcceptedInboundOccurrence,
        >,
    ) -> (
        crate::domain_computation::application_aftermath::WorthQueryInboundPublicationClaim,
        bool,
    ) {
        let mut custody = self.runtime.inbound_custody.lock().unwrap();
        (
            custody.claim_retryable_publication(accepted),
            custody.mark_publication_retryable(accepted),
        )
    }

    /// Reclaim expired signed custody after rechecking its canonical World
    /// terminal pair. Transport terminals retain their own canonical truth;
    /// only their compact accepted-message meaning expires here.
    pub fn cleanup_completed_inbound_occurrences(
        &self,
        handle: &WorthQueryInboundVerifierHandle,
        maximum_work: NonZeroUsize,
    ) -> Result<WorthQueryInboundCleanupReport, Denial> {
        self.with_host_advancement(|phase| {
            let execution = phase
                .execution_request_for(&self.runtime.product_runtime)
                .map_err(|cause| Denial::advancement(cause.into()))?;
            self.cleanup_completed_inbound_in_request(&execution, handle, maximum_work)
        })
        .map_err(Denial::advancement)?
    }

    pub fn cleanup_completed_inbound_in_request(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        handle: &WorthQueryInboundVerifierHandle,
        maximum_work: NonZeroUsize,
    ) -> Result<WorthQueryInboundCleanupReport, Denial> {
        let driver = self
            .runtime
            .dispatch_journal
            .begin_inbound_admission(execution)
            .map_err(|_| Denial::TerminalCleanupUnavailable)?;
        self.synchronize_durable_inbound(&driver, execution)?;
        let installed = self
            .installed_inbound_verifier(handle)
            .ok_or(Denial::ForeignVerifier)?;
        let sample = self
            .runtime
            .authorization_clock
            .sample(ApplicationCapabilityValidityTimeline::UnixEpochSeconds)
            .map_err(|_| Denial::TimeUnavailable)?;
        let AspectValue::UInt64(now) = sample.value() else {
            return Err(Denial::TimeUnavailable);
        };
        let limits = installed.contract.limits();
        let work = maximum_work
            .get()
            .min(usize::try_from(limits.maximum_cleanup_work.get()).unwrap_or(usize::MAX));
        let correlations = self
            .runtime
            .inbound_custody
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .eligible_expired_terminal_correlations(handle.operation(), *now, work);
        if !correlations.is_empty() {
            self.verify_completed_inbound_for_cleanup(&correlations, *now)
                .map_err(|_| Denial::TerminalCleanupUnavailable)?;
        }
        let compact = self
            .runtime
            .inbound_custody
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .eligible_expired_compact_terminals(
                handle.operation(),
                *now,
                work - correlations.len(),
            );
        for (key, correlation, original, completion) in &compact {
            let terminal = self
                .runtime
                .primary_provider
                .lookup_completed_inbound(correlation)
                .map_err(|_| Denial::TerminalCleanupUnavailable)?
                .ok_or(Denial::TerminalCleanupUnavailable)?;
            if terminal.operation() != handle.operation()
                || terminal.original_world_commit() != original
                || terminal.completion_world_commit() != completion
            {
                return Err(Denial::TerminalCleanupUnavailable);
            }
            driver
                .expire(key.clone(), &terminal, *now, execution)
                .map_err(|_| Denial::TerminalCleanupUnavailable)?;
        }
        for correlation in &correlations {
            let key = self
                .runtime
                .inbound_custody
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .recorded_message_for_correlation(correlation)
                .ok_or(Denial::TerminalCleanupUnavailable)?;
            let terminal = self
                .runtime
                .primary_provider
                .lookup_completed_inbound(correlation)
                .map_err(|_| Denial::TerminalCleanupUnavailable)?
                .ok_or(Denial::TerminalCleanupUnavailable)?;
            driver
                .expire(key, &terminal, *now, execution)
                .map_err(|_| Denial::TerminalCleanupUnavailable)?;
        }
        let mut custody = self
            .runtime
            .inbound_custody
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let settled = custody.cleanup_completed_exact(handle.operation(), *now, &correlations);
        let compact = custody.cleanup_compact_exact(handle.operation(), *now, &compact);
        Ok(settled.combine(compact))
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Schema: worth_query_installation::facade::ApplicationSchema>
        WorthQueryPrimaryGraphApplicationRuntime<Schema>
    {
        #[doc(hidden)]
        pub fn retained_accepted_for_cleanup_test_for_test(
            &self,
            correlation: &crate::domain_computation::application_aftermath::ExternalEffectCorrelationIdentity,
        ) -> Option<
            std::sync::Arc<
                crate::domain_computation::application_aftermath::WorthQueryAcceptedInboundOccurrence,
            >,
        >{
            Self::retained_accepted_for_cleanup_test(self, correlation)
        }
    }

    impl<Schema: worth_query_installation::facade::ApplicationSchema>
        WorthQueryPrimaryGraphApplicationRuntime<Schema>
    {
        #[doc(hidden)]
        pub fn stale_publication_claim_for_cleanup_test_for_test(
            &self,
            accepted: &std::sync::Arc<
                crate::domain_computation::application_aftermath::WorthQueryAcceptedInboundOccurrence,
            >,
        ) -> (
            crate::domain_computation::application_aftermath::WorthQueryInboundPublicationClaim,
            bool,
        ) {
            Self::stale_publication_claim_for_cleanup_test(self, accepted)
        }
    }
}
