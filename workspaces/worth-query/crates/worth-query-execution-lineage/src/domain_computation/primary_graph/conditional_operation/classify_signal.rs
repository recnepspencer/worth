//! Pure bridge signal decision classifier.
use worth_runtime_bridge::facade::BridgeConditionalDecisionEvidence;

pub fn classify_bridge_signal(
    evidence: &BridgeConditionalDecisionEvidence,
) -> worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision {
    super::execution_provenance::signal_decision(evidence.signal().class())
}
