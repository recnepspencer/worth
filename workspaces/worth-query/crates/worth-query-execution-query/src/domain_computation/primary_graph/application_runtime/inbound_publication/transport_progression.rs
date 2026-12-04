//! Transport-specific admission and custody around the shared publication lane.
use super::installed_transport::{
    InstalledTransportCompletion, InstalledTransportPublicationDenial as Denial,
    InstalledTransportPublicationOutcome as Outcome, PerformedInstalledTransportCompletion,
    UnpublishedInstalledTransportCompletion,
};
use super::outcome::WorthQueryInboundPublicationDenial;
use super::progression::{CompletionEvidence, CompletionProgress, PendingCompletion};
use std::sync::Arc;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_installation::facade::ApplicationSchema;
use {
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(super) fn publish_installed_transport_completion(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        evidence: Arc<InstalledTransportCompletion>,
        request: &WorthQueryRequestScope,
    ) -> (Outcome, Option<PendingCompletion<'_>>) {
        let incarnation = match self.admit_completion_owner(evidence.committed()) {
            Ok(incarnation) => incarnation,
            Err(denial) => return (Outcome::Denied(evidence, transport_denial(denial)), None),
        };
        let binding = match self
            .admit_installed_transport_completion_binding(execution, evidence.committed())
        {
            Ok(binding) => binding,
            Err(_) => return (Outcome::Denied(evidence, Denial::BindingUnavailable), None),
        };
        match self.progress_completion(
            execution,
            phase,
            CompletionEvidence::Transport(&evidence, &binding),
            incarnation,
            request,
        ) {
            CompletionProgress::AlreadyCompleted => (Outcome::AlreadyCompleted, None),
            CompletionProgress::AtomicPerformed(..) => {
                unreachable!("transport completion has no domain mutation")
            }
            CompletionProgress::Performed(publication, guard) => (
                Outcome::Performed(PerformedInstalledTransportCompletion::new(
                    evidence,
                    binding,
                    incarnation,
                    publication,
                )),
                Some(guard),
            ),
            CompletionProgress::ProductUnpublished(unpublished, guard) => (
                Outcome::ProductUnpublished(UnpublishedInstalledTransportCompletion::new(
                    evidence,
                    unpublished,
                )),
                Some(guard),
            ),
            CompletionProgress::AtomicUnresolved(..) => {
                unreachable!("installed transport does not execute a domain mutation")
            }
            CompletionProgress::NoEffect | CompletionProgress::Rejected(_) => {
                (Outcome::NoEffect(evidence), None)
            }
            CompletionProgress::Denied(denial) => {
                (Outcome::Denied(evidence, transport_denial(denial)), None)
            }
        }
    }
}

pub fn transport_denial(denial: WorthQueryInboundPublicationDenial) -> Denial {
    use WorthQueryInboundPublicationDenial as Inbound;
    match denial {
        Inbound::ExecutionDenied(cause) => Denial::ExecutionDenied(cause),
        Inbound::ForeignRelationalRuntime => Denial::ForeignRelationalRuntime,
        Inbound::ForeignProductWorld => Denial::ForeignProductWorld,
        Inbound::OriginalPublicationCommitMismatch => Denial::OriginalPublicationCommitMismatch,
        Inbound::ProductAdmission => Denial::ProductAdmission,
        Inbound::CompletionPreparation(cause) => Denial::CompletionPreparation(cause),
        Inbound::TerminalIndexUnavailable => Denial::TerminalIndexUnavailable,
        Inbound::CorrelationAlreadyOwned => Denial::CorrelationAlreadyOwned,
        Inbound::PublicationPermit => Denial::PublicationPermit,
    }
}
