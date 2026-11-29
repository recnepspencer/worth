//! Reconcile an indeterminate inbound outcome against the performed World marker.

use super::*;
use crate::domain_computation::primary_graph::WorthQueryApplicationUncommitted;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(super) fn observe_atomic_inbound_recovery(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        accepted: &Arc<WorthQueryAcceptedInboundOccurrence>,
        outcome: Arc<Mutex<WorthQueryApplicationUncommitted>>,
    ) -> RecoveryStep {
        // An index observation can resolve an unknown commit answer. Explicit
        // preparation and cleanup owners must retain their own custody.
        let indeterminate = matches!(
            &*outcome
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            WorthQueryApplicationUncommitted::Indeterminate(_)
        );
        if !indeterminate {
            return RecoveryStep::Retain(
                State::AtomicUnresolved(outcome),
                Err(Denial::RecoveryUnavailable),
            );
        }
        match self.settle_atomic_inbound_original(execution, accepted) {
            Ok(commit) => RecoveryStep::RecordedTerminal(commit),
            Err(denial) => RecoveryStep::Retain(State::AtomicUnresolved(outcome), Err(denial)),
        }
    }

    fn settle_atomic_inbound_original(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        accepted: &Arc<WorthQueryAcceptedInboundOccurrence>,
    ) -> Result<worth_runtime_world::facade::CompositeCommitIdentity, Denial> {
        execution
            .consult()
            .map_err(|cause| Denial::ExecutionDenied(advancement_denial(cause)))?;
        let owner = accepted.owner();
        let original = owner.committed_product_publication();
        let provider = &self.runtime.primary_provider;
        let terminal = provider
            .lookup_completed_inbound(owner.record().correlation())
            .map_err(|_| Denial::TerminalCleanupUnavailable)?
            .filter(|terminal| {
                terminal.matches_effect(accepted.operation(), accepted.claims())
                    && terminal.matches_completion_operation(accepted.completion_operation())
                    && terminal.matches_original_dispatch(
                        owner.record(),
                        owner.commit_reference(),
                        original.composite_commit(),
                        original.product_incarnation(),
                    )
            })
            .ok_or(Denial::RecoveryUnavailable)?;
        provider
            .release_recorded_terminal_dispatch_provenance(owner, &terminal)
            .map_err(|_| Denial::TerminalCleanupUnavailable)?;
        // Durable acknowledgement is performed before the maintenance claim is
        // released. A stopped acknowledgement leaves the same original owned.
        self.acknowledge_retained_inbound_terminal(execution, accepted)?;
        provider.clear_inbound_completion_publication_pending(owner.record().correlation());
        Ok(terminal.completion_world_commit().clone())
    }
}
