use super::atomic::InboundApplication;
use super::completion_publication::{CompletionPreparationDenial, PreparedCompletionPublication};
use crate::domain_computation::execution_runtime::product_world::publication_denial::{
    WorthQueryProductPublicationDenial as PublicationDenial,
    WorthQueryProductPublicationOutcome as PublicationOutcome,
};
use crate::domain_computation::primary_graph::application_contribution::advancement_denial;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use worth_query_execution_contracts::facade::WorthQueryInboundCompletionPreparationDenial as Preparation;
use worth_query_execution_lineage::facade::ports::ProductUnpublishedApplicationInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_relational::facade::mvcc::ValidatedRelationalProposal;

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_installation::facade::ApplicationSchema;

use super::installed_transport::InstalledTransportCompletion;
use super::outcome::{
    WorthQueryInboundPublicationDenial as Denial, WorthQueryInboundPublicationOutcome as Outcome,
    WorthQueryPerformedInboundCompletion, WorthQueryUnpublishedInboundCompletion,
};
use crate::domain_computation::application_aftermath::WorthQueryAcceptedInboundOccurrence;
use crate::domain_computation::execution_runtime::product_world::WorthQueryReservedProductPublicationReceipt;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::WorthQueryProductUnpublishedApplication;

use crate::domain_computation::primary_graph::provider::WorthQueryPrimaryGraphProvider;
use crate::domain_computation::primary_graph::{
    WorthQueryCommittedDispatchOutboxObservation, WorthQueryInstalledTransportCompletionBinding,
};
use worth_query_execution_contracts::facade::ExternalEffectCorrelationIdentity;
use worth_runtime_world::facade::ProductBranchIncarnation;

pub(in crate::domain_computation::primary_graph::application_runtime) use super::pending::{
    PendingCompletion, RetryCompletion,
};

pub(super) enum CompletionEvidence<'a> {
    Signed(
        &'a Arc<WorthQueryAcceptedInboundOccurrence>,
        Option<&'a InboundApplication>,
    ),
    Transport(
        &'a InstalledTransportCompletion,
        &'a WorthQueryInstalledTransportCompletionBinding,
    ),
}

impl CompletionEvidence<'_> {
    fn original(&self) -> &WorthQueryCommittedDispatchOutboxObservation {
        match self {
            Self::Signed(accepted, _) => accepted.owner(),
            Self::Transport(evidence, _) => evidence.committed(),
        }
    }
}

pub(super) enum CompletionProgress<'a> {
    AlreadyCompleted,
    Performed(
        crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationReceipt,
        PendingCompletion<'a>,
    ),
    AtomicPerformed(PendingCompletion<'a>),
    ProductUnpublished(WorthQueryProductUnpublishedApplication, PendingCompletion<'a>),
    AtomicUnresolved(
        crate::domain_computation::primary_graph::WorthQueryApplicationUncommitted,
        PendingCompletion<'a>,
    ),
    NoEffect,
    Rejected(PendingCompletion<'a>),
    Denied(Denial),
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(in crate::domain_computation::primary_graph::application_runtime) fn publish_inbound_completion(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        accepted: Arc<WorthQueryAcceptedInboundOccurrence>,
        request: &WorthQueryRequestScope,
        outer: Option<&InboundApplication>,
    ) -> (Outcome, Option<PendingCompletion<'_>>) {
        let incarnation = match self.admit_completion_owner(accepted.owner()) {
            Ok(incarnation) => incarnation,
            Err(denial) => return (Outcome::Denied(denial), None),
        };
        match self.progress_completion(
            execution,
            phase,
            CompletionEvidence::Signed(&accepted, outer),
            incarnation,
            request,
        ) {
            CompletionProgress::AlreadyCompleted => (Outcome::AlreadyCompleted, None),
            CompletionProgress::Performed(publication, guard) => (
                Outcome::Performed(WorthQueryPerformedInboundCompletion::new(
                    accepted,
                    incarnation,
                    publication,
                )),
                Some(guard),
            ),
            CompletionProgress::AtomicPerformed(guard) => (Outcome::AtomicPerformed, Some(guard)),
            CompletionProgress::ProductUnpublished(unpublished, guard) => (
                Outcome::ProductUnpublished(WorthQueryUnpublishedInboundCompletion::new(
                    accepted,
                    unpublished,
                )),
                Some(guard),
            ),
            CompletionProgress::AtomicUnresolved(unresolved, guard) => {
                (Outcome::AtomicUnresolved(unresolved), Some(guard))
            }
            CompletionProgress::NoEffect => (Outcome::NoEffect, None),
            CompletionProgress::Rejected(guard) => (Outcome::Rejected, Some(guard)),
            CompletionProgress::Denied(denial) => (Outcome::Denied(denial), None),
        }
    }

    pub(super) fn admit_completion_owner(
        &self,
        owner: &WorthQueryCommittedDispatchOutboxObservation,
    ) -> Result<ProductBranchIncarnation, Denial> {
        let original = owner.committed_product_publication();
        let runtime_instance = self
            .runtime
            .product_runtime
            .source()
            .authoritative_source_profile()
            .runtime_instance_id();
        if owner.relational_runtime_instance_id() != runtime_instance {
            return Err(Denial::ForeignRelationalRuntime);
        }
        if original.product_branch().owner_identity()
            != self.runtime.product_runtime.owner_ref().owner_identity()
        {
            return Err(Denial::ForeignProductWorld);
        }
        if owner.commit_reference() != original.relational_commit() {
            return Err(Denial::OriginalPublicationCommitMismatch);
        }
        Ok(original.product_incarnation())
    }

    pub(super) fn progress_completion(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        evidence: CompletionEvidence<'_>,
        incarnation: ProductBranchIncarnation,
        request: &WorthQueryRequestScope,
    ) -> CompletionProgress<'_> {
        use CompletionProgress as Progress;
        let publication_execution =
            match execution_request_for(phase, &self.runtime.product_runtime) {
                Ok(execution) => execution,
                Err(cause) => return Progress::Denied(Denial::ExecutionDenied(cause.into())),
            };
        let provider = &self.runtime.primary_provider;
        let correlation = *evidence.original().record().correlation();
        let lane = provider.application_branch_commit_lane_for_occurrence(incarnation);
        let coordination = lane.enter();
        let cost = match evidence {
            CompletionEvidence::Signed(accepted, _) => {
                self.inbound_cost_for_operation(accepted.operation())
            }
            CompletionEvidence::Transport(_, _) => None,
        };
        if let Some(cost) = &cost {
            cost.cost
                .terminal_key_probes
                .fetch_add(1, Ordering::Relaxed);
        }
        match provider.lookup_completed_inbound(&correlation) {
            Ok(Some(terminal)) => {
                let matches = match evidence {
                    CompletionEvidence::Signed(accepted, _) => {
                        terminal.matches_effect(accepted.operation(), accepted.claims())
                            && terminal.matches_original_dispatch(
                                accepted.owner().record(),
                                accepted.owner().commit_reference(),
                                accepted
                                    .owner()
                                    .committed_product_publication()
                                    .composite_commit(),
                                incarnation,
                            )
                    }
                    CompletionEvidence::Transport(evidence, binding) => {
                        terminal.matches_transport_observation(evidence, binding)
                    }
                };
                return if matches {
                    Progress::AlreadyCompleted
                } else {
                    Progress::Denied(Denial::CorrelationAlreadyOwned)
                };
            }
            Err(_) => return Progress::Denied(Denial::TerminalIndexUnavailable),
            Ok(None) => {}
        }
        let _permit = match evidence {
            CompletionEvidence::Transport(_, binding) => {
                match self.reserve_installed_transport_publication(binding) {
                    Ok(permit) => Some(permit),
                    Err(_) => return Progress::Denied(Denial::PublicationPermit),
                }
            }
            CompletionEvidence::Signed(..) => None,
        };
        let lease = match self
            .runtime
            .product_runtime
            .admit_product_occurrence(incarnation)
        {
            Ok(lease) => lease,
            Err(_) => return Progress::Denied(Denial::ProductAdmission),
        };
        if let Some(cost) = &cost {
            cost.cost
                .completion_candidate_prepares
                .fetch_add(1, Ordering::Relaxed);
        }
        let selected = match self.on_product(execution, lease) {
            Ok(selected) => selected,
            Err(_) => return Progress::Denied(Denial::ProductAdmission),
        };
        let lease = selected.product();
        if let CompletionEvidence::Signed(accepted, outer) = evidence
            && accepted.completion_operation().is_some()
        {
            let Some(outer) = outer else {
                return Progress::Denied(Denial::CompletionPreparation(
                    Preparation::DomainOperationRequired,
                ));
            };
            let Some(pending) = PendingCompletion::claim(provider, correlation) else {
                return Progress::Denied(Denial::PublicationPermit);
            };
            let lease_incarnation = (lease.product_branch(), incarnation);
            drop(selected);
            // The normal mutation pipeline acquires this lane for its own commit.
            drop(coordination);
            return self.publish_atomic(
                (publication_execution, phase),
                request,
                outer,
                lease_incarnation,
                accepted,
                pending,
            );
        }
        let candidate = match evidence {
            CompletionEvidence::Signed(accepted, _) => provider
                .validate_inbound_completion_proposal(
                    execution,
                    lease.relational_basis(),
                    accepted,
                ),
            CompletionEvidence::Transport(evidence, binding) => provider
                .validate_installed_transport_completion_proposal(
                    execution,
                    lease.relational_basis(),
                    evidence,
                    binding,
                ),
        };
        let candidate = match completion_candidate(candidate) {
            Ok(candidate) => candidate,
            Err(denial) => return Progress::Denied(denial),
        };
        let binding = lease.publication_binding();
        let recovery = binding.recovery();
        let prepared = match PreparedCompletionPublication::prepare(
            provider, &binding, candidate, request, execution,
        ) {
            Ok(prepared) => prepared,
            Err(CompletionPreparationDenial::Native(cause)) => {
                return Progress::Denied(Denial::CompletionPreparation(cause))
            }
            Err(CompletionPreparationDenial::Opening(cause)) => {
                return Progress::Denied(match super::completion_publication::opening_request_stop(
                    cause,
                ) {
                    Some(stop) => Denial::ExecutionDenied(advancement_denial(stop)),
                    None => Denial::ProductAdmission,
                })
            }
            Err(CompletionPreparationDenial::Request(cause)) => return publication_denial(cause),
        };
        if let CompletionEvidence::Signed(accepted, _) = evidence {
            accepted.record_preparation_denial(prepared.preparation_denial());
        }
        let original = prepared.unpublished_recovery_handle();
        let terminal = WorthQueryReservedProductPublicationReceipt::new(
            binding.root_identity(),
            original.clone(),
            false,
            false,
            false,
        );
        let Some(pending) = PendingCompletion::claim(provider, correlation) else {
            return Progress::Denied(Denial::PublicationPermit);
        };
        if let Some(cost) = &cost {
            cost.cost
                .world_publication_attempts
                .fetch_add(1, Ordering::Relaxed);
        }
        let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            prepared.execute(publication_execution)
        })) {
            Ok(outcome) => outcome,
            Err(unwind) => match recovery.inspect_effects(&original) {
                // World owns any effect that escaped. Preserve that exact original
                // so a retry continues it instead of creating another completion.
                Ok(effects) => Ok(PublicationOutcome::ProductUnpublished(effects)),
                Err(_) => std::panic::resume_unwind(unwind),
            },
        };
        match outcome {
            Ok(PublicationOutcome::Performed(publication)) => {
                if let Some(cost) = &cost {
                    cost.cost
                        .world_performed_publications
                        .fetch_add(1, Ordering::Relaxed);
                }
                Progress::Performed(terminal.fill(publication.consume(), None), pending)
            }
            Ok(PublicationOutcome::ProductUnpublished(effects)) => Progress::ProductUnpublished(
                WorthQueryProductUnpublishedApplication::from_effects(
                    effects,
                    recovery,
                    provider.unpublished_idempotency_disposition(),
                ),
                pending,
            ),
            Err(cause) => publication_denial(cause),
        }
    }
}

fn publication_denial(
    cause: PublicationDenial<worth_runtime_world::facade::NoEffectCompositePublication>,
) -> CompletionProgress<'static> {
    match cause {
        PublicationDenial::ClockMismatch => CompletionProgress::Denied(Denial::ExecutionDenied(
            worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Resource(
                crate::domain_computation::primary_graph::WorthQueryManagedComputationResourceDenial::ForeignAdmissionClock,
            ),
        )),
        PublicationDenial::Stopped(stop) => CompletionProgress::Denied(Denial::ExecutionDenied(advancement_denial(stop))),
        PublicationDenial::Refused(_) => CompletionProgress::NoEffect,
    }
}

// Both entry routes keep HEAD's preparation-refusal posture. The complete
// refusal travels with the publication outcome rather than becoming a string.
pub fn completion_candidate(
    result: Result<ValidatedRelationalProposal, Preparation>,
) -> Result<ValidatedRelationalProposal, Denial> {
    match result {
        Ok(candidate) => Ok(candidate),
        Err(
            denial @ (Preparation::ExecutionDenied { .. }
            | Preparation::ExecutionControlStopped { .. }
            | Preparation::OriginalOutboxNotAnEntity
            | Preparation::ForeignOrStaleBasis
            | Preparation::AllocationDenied { .. }
            | Preparation::StagingAllocationDenied { .. }
            | Preparation::StagingCardinalityOverflow
            | Preparation::StagingInputDirectoryAllocationDenied { .. }
            | Preparation::StagingUnavailable
            | Preparation::ValidationUnavailable
            | Preparation::PreparationUnavailable
            | Preparation::SnapshotUnavailable
            | Preparation::InstalledBindingMismatch
            | Preparation::DispatchOwnerMismatch
            | Preparation::DomainOperationRequired),
        ) => Err(Denial::CompletionPreparation(denial)),
    }
}
