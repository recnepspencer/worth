use crate::canonical_digest::canonical_digest;

use std::sync::Arc;

use super::{
    BridgeSubscriptionCounters, BridgeSubscriptionDeliveryBufferLifecycleIdentity,
    BridgeSubscriptionDeliveryCostProfile,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSubscriptionDeliveryBufferPlan {
    buffer_lifecycle_identity: BridgeSubscriptionDeliveryBufferLifecycleIdentity,
    member_capacity: usize,
    counters: BridgeSubscriptionCounters,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeSubscriptionDeliveryBufferPlan {
    pub(crate) fn from_cost_profile(cost_profile: &BridgeSubscriptionDeliveryCostProfile) -> Self {
        let member_capacity = cost_profile.max_member_count();
        let canonical_basis = Arc::<str>::from(format!(
            "bridge-subscription-delivery-buffer-plan|cost-profile={}|member-capacity={}",
            cost_profile.cost_profile_identity().as_str(),
            member_capacity,
        ));
        let digest = canonical_digest(&canonical_basis);
        Self {
            buffer_lifecycle_identity:
                BridgeSubscriptionDeliveryBufferLifecycleIdentity::admit_bridge_owned(
                    digest.for_domain("bridge-subscription-delivery-buffer-lifecycle-id"),
                ),
            member_capacity,
            counters: BridgeSubscriptionCounters::from_delivery_buffer_plan(),
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-subscription-delivery-buffer-plan")),
        }
    }

    pub fn buffer_lifecycle_identity(&self) -> &BridgeSubscriptionDeliveryBufferLifecycleIdentity {
        &self.buffer_lifecycle_identity
    }

    pub fn member_capacity(&self) -> usize {
        self.member_capacity
    }

    pub fn counters(&self) -> &BridgeSubscriptionCounters {
        &self.counters
    }

    pub fn canonical_basis(&self) -> &str {
        self.canonical_basis.as_ref()
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}
