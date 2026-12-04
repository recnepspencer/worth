//! Installed application aftermath state.
use super::*;

pub struct ApplicationAftermathState {
    pub next_external_dispatch_attempt: AtomicU64,
    pub external_effect_transport: std::sync::OnceLock<std::sync::Arc<dyn WorthQueryExternalEffectTransport>>,
    pub inbound_verifiers: std::sync::Mutex<
        std::collections::BTreeMap<
            String,
            std::sync::Arc<super::inbound_occurrence::WorthQueryInstalledInboundVerifier>,
        >,
    >,
    pub inbound_custody: Arc<std::sync::Mutex<
        crate::domain_computation::application_aftermath::WorthQueryInboundCustody,
    >>,
    pub transport_completion_custody: std::sync::Mutex<
        super::inbound_publication::InstalledTransportCompletionCustody,
    >,
    pub inbound_maintenance_turn: AtomicU64,
    pub dispatch_journal: std::sync::Arc<crate::domain_computation::application_aftermath::dispatch_journal::WorthQueryDispatchJournal>,
    pub recovery_handles: Arc<WorthQueryRecoveryHandleRegistry>,
}
