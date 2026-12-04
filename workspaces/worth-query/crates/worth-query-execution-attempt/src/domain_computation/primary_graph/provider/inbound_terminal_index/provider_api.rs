//! Narrow provider facade over World-backed compact terminal evidence.

use super::source::InboundTerminalSourcePage;
use worth_runtime_world::facade::RuntimeWorldPerformedPublicationProtection;

use super::WorthQueryCanonicalInboundCompletion;
use crate::domain_computation::application_aftermath::WorthQueryInboundTerminalOwnerResult;
use crate::domain_computation::primary_graph::provider::WorthQueryPrimaryGraphProvider;
use crate::domain_computation::primary_graph::PerformedInstalledTransportCompletion;
use worth_query_execution_contracts::facade::ExternalEffectCorrelationIdentity;
use worth_query_execution_contracts::facade::WorthQueryInboundTerminalIndexDenial;

impl WorthQueryPrimaryGraphProvider {
    pub fn mark_inbound_completion_publication_pending(
        &self,
        correlation: &ExternalEffectCorrelationIdentity,
    ) {
        self.inbound_terminal_index.mark_pending(*correlation);
    }

    pub fn claim_inbound_completion_publication(
        &self,
        correlation: ExternalEffectCorrelationIdentity,
    ) -> bool {
        self.inbound_terminal_index.mark_pending(correlation)
    }

    pub fn clear_inbound_completion_publication_pending(
        &self,
        correlation: &ExternalEffectCorrelationIdentity,
    ) {
        self.inbound_terminal_index.clear_pending(correlation);
    }

    pub fn inbound_reconstruction_page(
        &self,
        maximum: std::num::NonZeroUsize,
    ) -> Result<InboundTerminalSourcePage, WorthQueryInboundTerminalIndexDenial> {
        self.inbound_terminal_index.reconstruction_page(maximum)
    }

    pub fn advance_inbound_reconstruction(
        &self,
        generation: u64,
        next: Option<ExternalEffectCorrelationIdentity>,
        rows: impl IntoIterator<Item = WorthQueryCanonicalInboundCompletion>,
    ) -> Result<bool, WorthQueryInboundTerminalIndexDenial> {
        self.inbound_terminal_index
            .advance_reconstruction(generation, next, rows)
    }

    pub fn abandon_inbound_reconstruction(&self) {
        self.inbound_terminal_index.abandon_reconstruction();
    }

    pub fn retain_canonical_inbound_terminal(
        &self,
        terminal: &WorthQueryInboundTerminalOwnerResult,
        protection: RuntimeWorldPerformedPublicationProtection,
    ) -> Result<(), WorthQueryInboundTerminalIndexDenial> {
        self.inbound_terminal_index.retain(terminal, protection)
    }

    pub fn retain_canonical_transport_terminal(
        &self,
        terminal: &PerformedInstalledTransportCompletion,
        protection: RuntimeWorldPerformedPublicationProtection,
    ) -> Result<(), WorthQueryInboundTerminalIndexDenial> {
        self.inbound_terminal_index
            .retain_transport(terminal, protection)
    }

    pub fn lookup_completed_inbound(
        &self,
        correlation: &ExternalEffectCorrelationIdentity,
    ) -> Result<Option<WorthQueryCanonicalInboundCompletion>, WorthQueryInboundTerminalIndexDenial>
    {
        self.inbound_terminal_index.lookup(correlation)
    }

    pub fn verify_completed_inbound_for_cleanup(
        &self,
        correlations: &[ExternalEffectCorrelationIdentity],
        now_unix_seconds: u64,
    ) -> Result<(), WorthQueryInboundTerminalIndexDenial> {
        self.inbound_terminal_index
            .verify_expired_for_cleanup(correlations, now_unix_seconds)
    }

    pub fn destroy_completed_inbound_index_for_test(&self) {
        self.inbound_terminal_index.destroy_derived();
    }
}

pub mod court_doors_for_test;

impl WorthQueryPrimaryGraphProvider {
    pub fn retain_readmitted_inbound_terminal(
        &self,
        sealed: WorthQueryCanonicalInboundCompletion,
        world: worth_runtime_world::facade::WorldObservedHomePublication,
        entity: worth_relational::facade::identity::EntityId,
    ) -> Result<(), WorthQueryInboundTerminalIndexDenial> {
        self.inbound_terminal_index
            .retain_readmitted(sealed, world, entity)
    }
}

impl WorthQueryPrimaryGraphProvider {
    pub fn retain_reconstructed_inbound_terminal(
        &self,
        sealed: WorthQueryCanonicalInboundCompletion,
        source: super::source::InboundTerminalSource,
    ) -> Result<(), WorthQueryInboundTerminalIndexDenial> {
        self.inbound_terminal_index
            .retain_reconstructed(sealed, source)
    }
}
