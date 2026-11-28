use super::BridgeSubscriptionCounters;

mod declaration;
mod lifecycle;
mod mixed_cause;
mod preview;

impl BridgeSubscriptionCounters {
    pub fn canonical_basis(&self) -> &str {
        self.canonical_basis.as_ref()
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}
