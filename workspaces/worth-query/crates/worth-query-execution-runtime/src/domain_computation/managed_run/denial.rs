use super::WorthQueryManagedRunCounters;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryManagedRunDenialKind {
    ForeignQueryRuntime,
    StaleInstallationGeneration,
    ResourceAttemptMismatch,
    BridgeManagedIntentMismatch,
    MissingBridgeSourceAuthority,
    ForeignRelationalRuntime,
    RelationalSnapshotMismatch,
    SemanticBasisMismatch,
    SemanticBasisUnsupported,
    UnverifiedProviderWork,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryManagedRunDenial {
    kind: WorthQueryManagedRunDenialKind,
    detail: &'static str,
    counters: WorthQueryManagedRunCounters,
}

impl WorthQueryManagedRunDenial {
    pub fn new(
        kind: WorthQueryManagedRunDenialKind,
        detail: &'static str,
        counters: WorthQueryManagedRunCounters,
    ) -> Self {
        Self {
            kind,
            detail,
            counters,
        }
    }

    pub fn kind(&self) -> WorthQueryManagedRunDenialKind {
        self.kind
    }

    pub fn detail(&self) -> &'static str {
        self.detail
    }

    pub fn counters(&self) -> &WorthQueryManagedRunCounters {
        &self.counters
    }
}

worth_query_admission::query_denial_report!(WorthQueryManagedRunDenial, _denial => worth_query_admission::query_denial_description!("query.runtime.managed_run", InvalidInput, "Managed run denied."));

impl std::error::Error for WorthQueryManagedRunDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
