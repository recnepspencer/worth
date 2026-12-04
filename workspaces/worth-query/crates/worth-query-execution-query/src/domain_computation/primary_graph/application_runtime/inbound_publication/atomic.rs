//! Publishes a declared domain operation and its inbound marker as one edit.
use std::{any::Any, sync::Arc};
use worth_query_execution_runtime::facade::request_execution::phase_custody::with_request_scope;

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;

use worth_query_installation::facade::ApplicationSchema;

mod original;

use super::outcome::WorthQueryInboundPublicationDenial as Denial;
use super::progression::{CompletionProgress, PendingCompletion};
use crate::basis::WorthQueryProductBranch;
use crate::domain_computation::application_aftermath::{
    WorthQueryAcceptedInboundOccurrence, WorthQueryInboundOccurrenceClaims,
};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationCommitReceipt, WorthQueryApplicationEffectProgram,
    WorthQueryApplicationUncommitted, WorthQueryPerformedInboundCompletion,
    WorthQueryPrimaryGraphApplicationRuntime, WorthQueryRecoveredApplicationCommitReceipt,
};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

pub type InboundApplication = dyn Any + Send + Sync;

/// One installed completion plan. Only the admission owner supplies accepted
/// custody and the branch on which that occurrence may publish.
pub struct InstalledInboundCompletion {
    operation: &'static str,
    publish:
        Box<dyn Fn(InboundCompletionRequest<'_, '_>) -> InboundDomainPublication + Send + Sync>,
}

impl InstalledInboundCompletion {
    pub fn new(
        operation: &'static str,
        publish: impl Fn(InboundCompletionRequest<'_, '_>) -> InboundDomainPublication
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            operation,
            publish: Box::new(publish),
        }
    }

    pub fn operation(&self) -> &'static str {
        self.operation
    }
}

/// Loan of the accepted occurrence at its authorized publication boundary.
pub struct InboundCompletionRequest<'a, 'phase> {
    pub application: &'a InboundApplication,
    pub branch: WorthQueryProductBranch,
    pub phase: &'a WorthQueryAdvancementPhase<'phase>,
    pub scope: &'a WorthQueryRequestScope,
    accepted: &'a Arc<WorthQueryAcceptedInboundOccurrence>,
}

impl InboundCompletionRequest<'_, '_> {
    pub fn claims(&self) -> &WorthQueryInboundOccurrenceClaims {
        self.accepted.claims()
    }

    pub fn bind<Schema, Operation, Input, Scope>(
        &self,
        program: &mut WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        program.bind_inbound_completion(Arc::clone(self.accepted))
    }
}

pub enum InboundDomainPublication {
    Committed(WorthQueryApplicationCommitReceipt),
    AlreadyCommitted(WorthQueryApplicationCommitReceipt),
    RecoveredCommitted(WorthQueryRecoveredApplicationCommitReceipt),
    Uncommitted(WorthQueryApplicationUncommitted),
    Refused,
    Rejected,
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(super) fn publish_atomic<'a>(
        &self,
        (execution, phase): (
            worth_execution::ExecutionRequest<'_, '_>,
            &WorthQueryAdvancementPhase<'_>,
        ),
        request: &WorthQueryRequestScope,
        application: &InboundApplication,
        (branch, incarnation): (
            WorthQueryProductBranch,
            worth_runtime_world::facade::ProductBranchIncarnation,
        ),
        accepted: &Arc<WorthQueryAcceptedInboundOccurrence>,
        pending: PendingCompletion<'a>,
    ) -> CompletionProgress<'a> {
        use worth_query_execution_contracts::facade::WorthQueryInboundCompletionPreparationDenial::DomainOperationRequired;
        use CompletionProgress as Progress;

        let installed = self.inbound_verifier_for_operation(accepted.operation());
        let Some(binding) = installed
            .as_ref()
            .and_then(|entry| entry.completion.as_ref())
            .filter(|entry| accepted.completion_operation() == Some(entry.operation()))
        else {
            return Progress::Denied(Denial::CompletionPreparation(DomainOperationRequired));
        };

        let outcome = with_request_scope(phase, &self.runtime.product_runtime, request, |phase| {
            (binding.publish)(InboundCompletionRequest {
                application,
                branch,
                phase: &phase,
                scope: request,
                accepted,
            })
        });
        use WorthQueryApplicationUncommitted as Uncommitted;
        match outcome {
            Ok(InboundDomainPublication::Committed(mut receipt)) => {
                let Some(publication) = receipt
                    .committed_product_publication()
                    .performed_publication()
                    .filter(|publication| {
                        self.runtime
                            .primary_provider
                            .performed_atomic_completion_contains_marker(publication, accepted)
                    })
                else {
                    return Progress::Denied(Denial::CompletionPreparation(
                        DomainOperationRequired,
                    ));
                };
                let performed = WorthQueryPerformedInboundCompletion::new(
                    Arc::clone(accepted),
                    incarnation,
                    publication.clone(),
                );
                let Some(_delivery) = receipt.take_performed_relational_product_change() else {
                    return Progress::Denied(Denial::TerminalIndexUnavailable);
                };
                self.retain_fresh_atomic_terminal(performed, pending)
            }
            Ok(InboundDomainPublication::AlreadyCommitted(receipt)) => {
                self.settle_atomic_live_original(&execution, accepted, &receipt, pending)
            }
            Ok(InboundDomainPublication::RecoveredCommitted(receipt)) => {
                self.settle_atomic_recovered_original(&execution, accepted, &receipt, pending)
            }
            Ok(InboundDomainPublication::Rejected) => Progress::Rejected(pending),
            Ok(InboundDomainPublication::Uncommitted(Uncommitted::ProductUnpublished(
                unpublished,
            ))) => Progress::ProductUnpublished(unpublished, pending),
            Ok(InboundDomainPublication::Uncommitted(
                unresolved @ (Uncommitted::CleanupRequired(_)
                | Uncommitted::Indeterminate(_)
                | Uncommitted::ProductPreparationPending(_)),
            )) => Progress::AtomicUnresolved(unresolved, pending),
            Ok(
                InboundDomainPublication::Uncommitted(
                    Uncommitted::ProductStale(_)
                    | Uncommitted::ProductPreparationRefused(_)
                    | Uncommitted::NoEffect(_)
                    | Uncommitted::OutputAdopted(_)
                    | Uncommitted::Stale(_)
                    | Uncommitted::Cancelled
                    | Uncommitted::TimedOut
                    | Uncommitted::Denied(_)
                    | Uncommitted::Aborted
                    | Uncommitted::Deferred(_),
                )
                | InboundDomainPublication::Refused,
            ) => Progress::NoEffect,
            Err(denial) => Progress::Denied(Denial::ExecutionDenied(denial)),
        }
    }
}
