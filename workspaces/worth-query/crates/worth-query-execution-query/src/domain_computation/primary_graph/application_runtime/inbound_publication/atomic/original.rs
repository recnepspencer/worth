//! Settle the exact combined original without minting a fresh delivery.

use std::num::NonZeroUsize;

use super::*;
use crate::domain_computation::primary_graph::provider::inbound_terminal_index::InboundTerminalSource;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(super) fn retain_fresh_atomic_terminal<'a>(
        &self,
        performed: WorthQueryPerformedInboundCompletion,
        pending: PendingCompletion<'a>,
    ) -> CompletionProgress<'a> {
        use crate::domain_computation::application_aftermath::WorthQueryInboundTerminalOwnerResult;

        let terminal = WorthQueryInboundTerminalOwnerResult::from_performed(performed);
        let commit = terminal.publication().publication().commit().identity();
        let Ok(protection) = self
            .product_runtime
            .owner_ref()
            .history_custody_port()
            .protect_performed_publication(commit)
        else {
            return CompletionProgress::Denied(Denial::TerminalIndexUnavailable);
        };
        // The mutation provider owns retirement of the publication receipt.
        if self
            .primary_provider
            .retain_canonical_inbound_terminal(&terminal, protection)
            .is_err()
        {
            return CompletionProgress::Denied(Denial::TerminalIndexUnavailable);
        }
        CompletionProgress::AtomicPerformed(pending)
    }

    pub(super) fn settle_atomic_live_original<'a>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        accepted: &WorthQueryAcceptedInboundOccurrence,
        receipt: &WorthQueryApplicationCommitReceipt,
        pending: PendingCompletion<'a>,
    ) -> CompletionProgress<'a> {
        let original = receipt.committed_product_publication();
        if original.performed_publication().is_some_and(|performed| {
            !self
                .primary_provider
                .performed_atomic_completion_contains_marker(performed, accepted)
        }) {
            return CompletionProgress::NoEffect;
        }
        self.settle_original_from_commit(execution, accepted, original.composite_commit(), pending)
    }

    pub(super) fn settle_atomic_recovered_original<'a>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        accepted: &WorthQueryAcceptedInboundOccurrence,
        receipt: &WorthQueryRecoveredApplicationCommitReceipt,
        pending: PendingCompletion<'a>,
    ) -> CompletionProgress<'a> {
        let provider = &self.primary_provider;
        let Some(entity) = provider.atomic_completion_entity(
            receipt.semantic_result().semantic().created_entities(),
            accepted,
        ) else {
            return CompletionProgress::NoEffect;
        };
        let observation = self.product_runtime.owner_ref().observation_port();
        if receipt.world_journal_position().is_none() {
            let Ok(world) = provider.observe_memory_publication_for_receipt(
                execution,
                receipt.commit_reference(),
                &observation,
            ) else {
                return CompletionProgress::Denied(Denial::TerminalIndexUnavailable);
            };
            return self.settle_original_from_commit(
                execution,
                accepted,
                world.composite_commit(),
                pending,
            );
        }
        let Ok(world) = provider.observe_home_publication_for_receipt(
            execution,
            receipt.commit_reference(),
            &observation,
        ) else {
            return CompletionProgress::Denied(Denial::TerminalIndexUnavailable);
        };
        self.settle_atomic_original(
            execution,
            accepted,
            InboundTerminalSource::Readmitted { world, entity },
            pending,
        )
    }

    fn settle_original_from_commit<'a>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        accepted: &WorthQueryAcceptedInboundOccurrence,
        commit: &worth_runtime_world::facade::CompositeCommitIdentity,
        pending: PendingCompletion<'a>,
    ) -> CompletionProgress<'a> {
        let Ok(protection) = self
            .product_runtime
            .owner_ref()
            .history_custody_port()
            .protect_performed_publication(commit)
        else {
            return CompletionProgress::Denied(Denial::TerminalIndexUnavailable);
        };
        self.settle_atomic_original(
            execution,
            accepted,
            InboundTerminalSource::Performed {
                protection,
                incarnation: accepted
                    .owner()
                    .committed_product_publication()
                    .product_incarnation(),
            },
            pending,
        )
    }

    fn settle_atomic_original<'a>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        accepted: &WorthQueryAcceptedInboundOccurrence,
        source: InboundTerminalSource,
        pending: PendingCompletion<'a>,
    ) -> CompletionProgress<'a> {
        let bound = NonZeroUsize::MAX;
        let Ok(terminal) = self.rebuild_terminal_from_source(execution, &source, bound, bound)
        else {
            return CompletionProgress::Denied(Denial::TerminalIndexUnavailable);
        };
        let owner = accepted.owner();
        let original = owner.committed_product_publication();
        if !terminal.matches_effect(accepted.operation(), accepted.claims())
            || !terminal.matches_original_dispatch(
                owner.record(),
                owner.commit_reference(),
                original.composite_commit(),
                original.product_incarnation(),
            )
        {
            return CompletionProgress::Denied(Denial::CorrelationAlreadyOwned);
        }
        if self
            .primary_provider
            .retain_reconstructed_inbound_terminal(terminal, source)
            .is_err()
        {
            return CompletionProgress::Denied(Denial::TerminalIndexUnavailable);
        }
        drop(pending);
        CompletionProgress::AlreadyCompleted
    }
}
