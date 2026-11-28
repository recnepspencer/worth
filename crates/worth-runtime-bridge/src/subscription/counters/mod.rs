use std::sync::Arc;

use crate::canonical_digest::canonical_digest;

mod accessors;
mod canonical_basis;
mod constructors;
mod values;

use canonical_basis::subscription_counters_canonical_basis;
use values::BridgeSubscriptionCounterValues;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSubscriptionCounters {
    values: BridgeSubscriptionCounterValues,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeSubscriptionCounters {
    pub fn zero() -> Self {
        Self::from_values(BridgeSubscriptionCounterValues::default())
    }

    fn from_values(values: BridgeSubscriptionCounterValues) -> Self {
        let canonical_basis = subscription_counters_canonical_basis(&values);
        let digest = canonical_digest(&canonical_basis).for_domain("bridge-subscription-counters");
        Self {
            values,
            canonical_basis,
            digest: Arc::from(digest),
        }
    }
}
