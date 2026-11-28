use crate::canonical_digest::canonical_digest;

use std::sync::Arc;

use super::{
    AdmittedBridgeSubscription, BridgeSubscriptionCounters, BridgeSubscriptionLifecycleIdentity,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BridgeSubscriptionLifecycleStateKind {
    ActivationReady,
}

impl BridgeSubscriptionLifecycleStateKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ActivationReady => "activation_ready",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSubscriptionLifecycleRecord {
    lifecycle_identity: BridgeSubscriptionLifecycleIdentity,
    admitted_subscription_identity: super::BridgeAdmittedSubscriptionIdentity,
    state_kind: BridgeSubscriptionLifecycleStateKind,
    counters: BridgeSubscriptionCounters,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeSubscriptionLifecycleRecord {
    pub(crate) fn new(
        admitted: &AdmittedBridgeSubscription,
        state_kind: BridgeSubscriptionLifecycleStateKind,
    ) -> Self {
        let canonical_basis = Arc::<str>::from(format!(
            "bridge-subscription-lifecycle|admitted={}|state={}",
            admitted.admitted_subscription_identity().as_str(),
            state_kind.as_str(),
        ));
        let digest = canonical_digest(&canonical_basis);
        Self {
            lifecycle_identity: BridgeSubscriptionLifecycleIdentity::admit_bridge_owned(
                digest.for_domain("bridge-subscription-lifecycle-id"),
            ),
            admitted_subscription_identity: admitted.admitted_subscription_identity().clone(),
            state_kind,
            counters: BridgeSubscriptionCounters::from_lifecycle_record(),
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-subscription-lifecycle")),
        }
    }

    pub fn lifecycle_identity(&self) -> &BridgeSubscriptionLifecycleIdentity {
        &self.lifecycle_identity
    }

    pub fn admitted_subscription_identity(&self) -> &super::BridgeAdmittedSubscriptionIdentity {
        &self.admitted_subscription_identity
    }

    pub fn state_kind(&self) -> BridgeSubscriptionLifecycleStateKind {
        self.state_kind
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSubscriptionActivationReady {
    admitted: AdmittedBridgeSubscription,
    lifecycle_record: BridgeSubscriptionLifecycleRecord,
    counters: BridgeSubscriptionCounters,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeSubscriptionActivationReady {
    pub(crate) fn prepare(admitted: &AdmittedBridgeSubscription) -> Self {
        let lifecycle_record = BridgeSubscriptionLifecycleRecord::new(
            admitted,
            BridgeSubscriptionLifecycleStateKind::ActivationReady,
        );
        let canonical_basis = Arc::<str>::from(format!(
            "bridge-subscription-activation-ready|admitted={}|lifecycle={}",
            admitted.admitted_subscription_identity().as_str(),
            lifecycle_record.lifecycle_identity().as_str(),
        ));
        let digest =
            canonical_digest(&canonical_basis).for_domain("bridge-subscription-activation-ready");
        Self {
            admitted: admitted.clone(),
            lifecycle_record,
            counters: BridgeSubscriptionCounters::from_lifecycle_record(),
            canonical_basis,
            digest: Arc::from(digest),
        }
    }

    pub fn admitted(&self) -> &AdmittedBridgeSubscription {
        &self.admitted
    }

    pub fn lifecycle_record(&self) -> &BridgeSubscriptionLifecycleRecord {
        &self.lifecycle_record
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
