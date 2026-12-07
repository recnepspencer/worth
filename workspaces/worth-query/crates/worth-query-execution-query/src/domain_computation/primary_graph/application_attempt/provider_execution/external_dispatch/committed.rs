//! One source-admitted, journal-owned physical send and its completion handoff.
use super::*;
use crate::domain_computation::application_aftermath::dispatch_external_effect;
use crate::domain_computation::primary_graph::{
    InstalledTransportCompletion, InstalledTransportResumeOutcome,
};

use worth_query_execution_attempt::facade::domain_computation::primary_graph::provider::outstanding_dispatch::{
    OutstandingDispatchInFlightLease, scoped_transport::ScopedTransportDispatchLease,
};

enum CommittedContact {
    Untracked,
    Inbound(OutstandingDispatchInFlightLease),
    ScopedTransport(ScopedTransportDispatchLease),
}

impl From<Option<OutstandingDispatchInFlightLease>> for CommittedContact {
    fn from(lease: Option<OutstandingDispatchInFlightLease>) -> Self {
        lease.map_or(Self::Untracked, Self::Inbound)
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn perform_committed_external_dispatch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        transport: &dyn WorthQueryExternalEffectTransport,
        committed: crate::domain_computation::primary_graph::WorthQueryCommittedDispatchOutboxObservation,
        request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        mut observe: impl FnMut(OriginalDispatchObservation<'_>),
    ) -> Result<WorthQueryExternalEffectDispatch, WorthQueryExternalDispatchPreparationDenial> {
        self.require_environment_dispatch(
            &committed.commit_reference().branch_id,
            &committed,
            phase,
            request,
        )?;
        if committed.record().inbound().is_some()
            && self.has_retained_installed_transport_completion(committed.record().correlation())
        {
            let resumed = self.resume_installed_transport_completion(
                execution,
                phase,
                committed.record().correlation(),
                request,
            );
            if matches!(resumed, InstalledTransportResumeOutcome::Performed) {
                let _ = self.progress_retained_inbound_occurrence(
                    execution,
                    phase,
                    *committed.record().correlation().bytes(),
                    request,
                    None,
                );
            }
            return Err(match resumed {
                InstalledTransportResumeOutcome::Performed => {
                    WorthQueryExternalDispatchPreparationDenial::AlreadyCompleted
                }
                InstalledTransportResumeOutcome::Pending(reason) => {
                    reason.dispatch_preparation_denial()
                }
            });
        }
        let completion_owner = committed.clone();
        let runtime = &self.product_runtime;
        let environment =
            runtime.environment_of_relational(&completion_owner.commit_reference().branch_id.0);
        let prepared = self.admit_external_dispatch_attempt(committed).map_err(|cause| {
            use worth_foundational::facade::OutboundPosture;
            use worth_query_execution_contracts::facade::WorthQueryExternalDispatchAdmissionDenial as Denial;
            if environment.as_deref().is_some_and(|owner| owner.isolation().outbound() == OutboundPosture::Scoped)
                && !matches!(cause, Denial::ForeignRelationalRuntime | Denial::ForeignProductWorld | Denial::PublicationCommitMismatch)
            {
                self.primary_provider.release_contained_dispatch(completion_owner.record().correlation());
            }
            denial::from_attempt_admission(cause)
        })?;
        let mut in_flight =
            self.begin_committed_contact(execution, &completion_owner, environment.as_deref())?;
        // Durable before contact: a refused record returns before the transport.
        self.record_original_transport_binding(execution, &completion_owner)
            .map_err(durable_attempt::attempt_record_denial)?;
        let contact = self.begin_durable_dispatch_contact(execution, completion_owner.record())?;
        let admitted = if contact.is_recorded() {
            prepared
                .admit_recorded(&contact)
                .map_err(denial::from_attempt_admission)?
        } else {
            prepared
                .admit_memory()
                .map_err(denial::from_attempt_admission)?
        }
        .in_environment(
            environment
                .as_deref()
                .map(|environment| environment.domain()),
        );
        let dispatch = match dispatch_external_effect(transport, admitted, || {
            observe(OriginalDispatchObservation::Starting);
            match &mut in_flight {
                CommittedContact::Inbound(lease) => lease.mark_contact_started(),
                CommittedContact::ScopedTransport(lease) => lease.mark_contact_started(),
                CommittedContact::Untracked => {}
            }
            contact.mark_contact_started()
        }) {
            Ok(dispatch) => dispatch,
            Err(denial) => {
                use crate::domain_computation::application_aftermath::dispatch_journal::ExternalEffectNoEffectCause;
                use crate::domain_computation::application_aftermath::WorthQueryAftermathDerivationFailure as Failure;
                use worth_query_execution_contracts::facade::QueryDispatchRecordedObservation;
                // Every derivation failure precedes the transport call.
                contact.observe(
                    execution,
                    QueryDispatchRecordedObservation::ProvenNoEffect(
                        ExternalEffectNoEffectCause::ContactNotStarted,
                    ),
                );
                return Err(match denial {
                    Failure::RuntimeTimeUnavailable => {
                        WorthQueryExternalDispatchPreparationDenial::TimeObservationDenied
                    }
                    Failure::RetentionCapacityExhausted
                    | Failure::RetentionIdentityExhausted
                    | Failure::SnapshotIdentityExhausted
                    | Failure::BasisRejected
                    | Failure::DigestRejected
                    | Failure::EmptyCorrelationBasis
                    | Failure::MissingExternalPayload => {
                        WorthQueryExternalDispatchPreparationDenial::CanonicalDerivationDenied
                    }
                });
            }
        };
        // Durable before live: the record precedes every observer of the outcome.
        let observation = durable_attempt::recorded_observation(&dispatch);
        contact.observe(execution, observation);
        if let CommittedContact::ScopedTransport(lease) = &mut in_flight {
            lease.observe(observation);
        }
        let awaits_signed_completion = completion_owner
            .record()
            .inbound()
            .is_some_and(|route| route.completion_operation().is_some());
        if dispatch.is_external_completion()
            && awaits_signed_completion
            && let CommittedContact::Inbound(lease) = &in_flight
        {
            lease.await_atomic_completion();
        }
        observe(OriginalDispatchObservation::Observed(&dispatch));
        if dispatch.is_external_completion()
            && !awaits_signed_completion
            && let CommittedContact::Inbound(in_flight) = in_flight
        {
            let evidence =
                InstalledTransportCompletion::from_observed_dispatch(completion_owner, &dispatch)
                    .map_err(|_| {
                    WorthQueryExternalDispatchPreparationDenial::CanonicalDerivationDenied
                })?;
            // The original outbox reserved finite provenance before transport.
            // Keep its actual completion observation even if World needs retry.
            let _ = self.record_installed_transport_completion(evidence, in_flight);
            if matches!(
                self.resume_installed_transport_completion(
                    execution,
                    phase,
                    dispatch.correlation(),
                    request
                ),
                InstalledTransportResumeOutcome::Performed,
            ) {
                // A callback may have entered signed custody while the
                // physical send was still in flight. Transport terminal truth
                // now owns the effect; release that redundant accepted slot.
                let _ = self.progress_retained_inbound_occurrence(
                    execution,
                    phase,
                    *dispatch.correlation().bytes(),
                    request,
                    None,
                );
            }
        }
        Ok(dispatch)
    }

    fn begin_committed_contact(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        original: &crate::domain_computation::primary_graph::WorthQueryCommittedDispatchOutboxObservation,
        environment: Option<
            &crate::domain_computation::execution_runtime::product_world::GovernedEnvironment,
        >,
    ) -> Result<CommittedContact, WorthQueryExternalDispatchPreparationDenial> {
        use crate::domain_computation::primary_graph::provider::outstanding_dispatch::WorthQueryOutstandingInFlightDenial;
        use worth_foundational::facade::OutboundPosture;
        let provider = &self.primary_provider;
        if !environment.is_some_and(|owner| owner.isolation().outbound() == OutboundPosture::Scoped)
        {
            return provider
                .begin_external_dispatch_in_flight(original)
                .map(CommittedContact::from)
                .map_err(denial::from_in_flight);
        }
        let publication = original.committed_product_publication();
        let occurrence = publication.product_incarnation();
        let lane = provider.application_branch_commit_lane_for_occurrence(occurrence);
        let runtime = &self.product_runtime;
        let record = original.record();
        let retired = || {
            WorthQueryExternalDispatchPreparationDenial::EnvironmentIsolated(
                worth_foundational::facade::OutboundDecision::EffectQuarantinedByForkPolicy,
            )
        };
        let admit_scope = || {
            let commit = lane.try_enter().ok_or_else(|| {
                denial::from_in_flight(WorthQueryOutstandingInFlightDenial::PendingPublication)
            })?;
            let branch = runtime.admit_product_occurrence(occurrence).map_err(|_| {
                denial::from_in_flight(WorthQueryOutstandingInFlightDenial::Missing)
            })?;
            let admit_new = runtime
                .admits_scoped_dispatch_contact(publication.product_branch().name().as_str());
            if record.inbound().is_some()
                && !admit_new
                && !provider.dispatch_contact_started(record.correlation())
            {
                return Err(retired());
            }
            Ok((commit, branch, admit_new))
        };
        let (_commit, _branch, admit_new) = admit_scope()
            .inspect_err(|_| provider.release_contained_dispatch(record.correlation()))?;
        if record.inbound().is_none() {
            return provider
                .begin_scoped_transport_dispatch(original, admit_new)
                .map(CommittedContact::ScopedTransport)
                .map_err(|cause| match cause {
                    WorthQueryOutstandingInFlightDenial::Missing => retired(),
                    other => denial::from_in_flight(other),
                });
        }
        let lease = match provider.begin_external_dispatch_in_flight(original) {
            Err(WorthQueryOutstandingInFlightDenial::Missing) if admit_new => {
                provider
                    .reserve_dispatch_for_contact(
                        execution,
                        original,
                        &runtime.owner_ref().observation_port(),
                        &runtime.owner_ref().inspection_port(),
                    )
                    .map_err(WorthQueryExternalDispatchPreparationDenial::OwnerReadDenied)?;
                provider.begin_external_dispatch_in_flight(original)
            }
            admitted => admitted,
        }
        .map_err(denial::from_in_flight)?;
        Ok(CommittedContact::from(lease.map(
            OutstandingDispatchInFlightLease::releasing_uncontacted,
        )))
    }
}
