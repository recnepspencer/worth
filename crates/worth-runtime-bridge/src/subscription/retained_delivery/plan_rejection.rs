use std::sync::Arc;

use crate::canonical_digest::canonical_digest;

use super::super::BridgeSubscriptionCounters;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeSubscriptionDeliveryReplayPlanRejectionKind {
    EmptyRetainedWindowSet,
    ActiveSubscriptionMismatch,
    AdmittedSubscriptionMismatch,
    BasisMismatch,
    DeliveryFamilyMismatch,
    RetainedWindowReplayReadinessBlocked,
    RetainedWindowNotAfterCheckpoint,
    RetainedWindowSequenceAmbiguous,
}

impl BridgeSubscriptionDeliveryReplayPlanRejectionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyRetainedWindowSet => "empty_retained_window_set",
            Self::ActiveSubscriptionMismatch => "active_subscription_mismatch",
            Self::AdmittedSubscriptionMismatch => "admitted_subscription_mismatch",
            Self::BasisMismatch => "basis_mismatch",
            Self::DeliveryFamilyMismatch => "delivery_family_mismatch",
            Self::RetainedWindowReplayReadinessBlocked => {
                "retained_window_replay_readiness_blocked"
            }
            Self::RetainedWindowNotAfterCheckpoint => "retained_window_not_after_checkpoint",
            Self::RetainedWindowSequenceAmbiguous => "retained_window_sequence_ambiguous",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSubscriptionDeliveryReplayPlanRejection {
    rejection_kind: BridgeSubscriptionDeliveryReplayPlanRejectionKind,
    rejection_context: Arc<str>,
    counters: BridgeSubscriptionCounters,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeSubscriptionDeliveryReplayPlanRejection {
    pub(super) fn new(
        rejection_kind: BridgeSubscriptionDeliveryReplayPlanRejectionKind,
        rejection_context: impl Into<Arc<str>>,
    ) -> Self {
        let rejection_context = rejection_context.into();
        let canonical_basis = Arc::<str>::from(format!(
            "bridge-subscription-delivery-replay-plan-rejection|kind={}|context={}",
            rejection_kind.as_str(),
            rejection_context.as_ref()
        ));
        let digest = canonical_digest(&canonical_basis)
            .for_domain("bridge-subscription-delivery-replay-plan-rejection");
        Self {
            rejection_kind,
            rejection_context,
            counters: BridgeSubscriptionCounters::from_delivery_replay_plan_rejection(),
            canonical_basis,
            digest: Arc::from(digest),
        }
    }

    pub fn rejection_kind(&self) -> BridgeSubscriptionDeliveryReplayPlanRejectionKind {
        self.rejection_kind
    }

    pub fn rejection_context(&self) -> &str {
        self.rejection_context.as_ref()
    }

    pub fn counters(&self) -> &BridgeSubscriptionCounters {
        &self.counters
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}
