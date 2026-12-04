//! Native causal reporting through the actual installed Bridge owner.
use worth_runtime_bridge::facade::{BridgeCausalEnvelopeConstructionStop, BridgeConditionalDenial};

#[derive(Debug)]
pub enum WorthQueryBridgeCausalReportingDenial {
    Owner(BridgeConditionalDenial),
    Envelope(BridgeCausalEnvelopeConstructionStop),
}
