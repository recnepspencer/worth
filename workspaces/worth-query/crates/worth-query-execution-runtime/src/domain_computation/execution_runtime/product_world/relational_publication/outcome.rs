use super::WorthQueryPerformedRelationalProductChange;

/// Delivery posture for a fresh World publication.
///
/// Success consumes the performed-change authority. Every other posture
/// returns that exact move-only authority so the caller can retain the
/// publication even when delivery cannot continue.
#[derive(Debug)]
pub enum WorthQueryPerformedRelationalProductChangeDeliveryOutcome {
    Success(worth_runtime_bridge::facade::BridgeCorrespondenceDeliveryReceipt),
    Denied {
        posture: worth_runtime_bridge::facade::BridgeCorrespondenceDeliveryDenial,
        change: WorthQueryPerformedRelationalProductChange,
    },
    Deferred {
        posture: worth_runtime_bridge::facade::BridgeCorrespondenceDeferred,
        change: WorthQueryPerformedRelationalProductChange,
    },
    Stale {
        posture: worth_runtime_bridge::facade::BridgeCorrespondenceStale,
        change: WorthQueryPerformedRelationalProductChange,
    },
    RebindRequired {
        posture: worth_runtime_bridge::facade::BridgeCorrespondenceRebindRequired,
        change: WorthQueryPerformedRelationalProductChange,
    },
    Failed {
        posture: worth_runtime_bridge::facade::BridgeCorrespondenceAdmissionFailure,
        change: WorthQueryPerformedRelationalProductChange,
    },
}

impl WorthQueryPerformedRelationalProductChangeDeliveryOutcome {
    pub const fn is_success(&self) -> bool {
        matches!(self, Self::Success(_))
    }

    pub const fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::Deferred { .. } | Self::Stale { .. } | Self::RebindRequired { .. }
        )
    }

    pub fn into_undelivered_change(self) -> Option<WorthQueryPerformedRelationalProductChange> {
        match self {
            Self::Success(_) => None,
            Self::Denied { change, .. }
            | Self::Deferred { change, .. }
            | Self::Stale { change, .. }
            | Self::RebindRequired { change, .. }
            | Self::Failed { change, .. } => Some(change),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorthQueryPerformedRelationalProductChangeDeliveryDenialKind {
    /// The receiving runtime refused the advancement's custody.
    ExecutionRequest(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial),
    ForeignProductRoot,
    ForeignProductOccurrence,
    ForeignConditionalOperation,
    ProductAdmission,
    ConditionalProductAdmission,
    BridgeRuntimeClosed,
    Bridge(worth_runtime_bridge::facade::BridgeConditionalDenialKind),
}

/// A denied delivery returns the unique performed witness to its caller.
#[derive(Debug)]
pub struct WorthQueryPerformedRelationalProductChangeDeliveryDenial {
    kind: WorthQueryPerformedRelationalProductChangeDeliveryDenialKind,
    detail: String,
    change: WorthQueryPerformedRelationalProductChange,
}

impl WorthQueryPerformedRelationalProductChangeDeliveryDenial {
    pub fn new(
        kind: WorthQueryPerformedRelationalProductChangeDeliveryDenialKind,
        detail: impl Into<String>,
        change: WorthQueryPerformedRelationalProductChange,
    ) -> Self {
        Self {
            kind,
            detail: detail.into(),
            change,
        }
    }

    pub fn kind(&self) -> WorthQueryPerformedRelationalProductChangeDeliveryDenialKind {
        self.kind.clone()
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub fn into_change(self) -> WorthQueryPerformedRelationalProductChange {
        self.change
    }
}

worth_query_admission::query_denial_report!(WorthQueryPerformedRelationalProductChangeDeliveryDenial, _denial => worth_query_admission::query_denial_description!("query.runtime.performed_relational_product_change_delivery", InvalidInput, "Performed relational product change delivery denied."));

impl std::error::Error for WorthQueryPerformedRelationalProductChangeDeliveryDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            WorthQueryPerformedRelationalProductChangeDeliveryDenialKind::ExecutionRequest(
                cause,
            ) => Some(cause),
            _ => None,
        }
    }
}
