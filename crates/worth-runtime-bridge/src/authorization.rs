mod contract;
mod denial;
mod evidence;
mod installation;
mod runtime;

pub use contract::{
    BridgeAuthorizationBindingIdentity, BridgeAuthorizationClauseContract,
    BridgeAuthorizationClauseObservation, BridgeAuthorizationInstallationRequest,
    BridgeAuthorizationObservation, BridgeAuthorizationRequirementContract,
    BridgeAuthorizationRequirementObservation, BridgeAuthorizationRuleContract,
    BridgeAuthorizationRuleObservation, BridgeRecordedActorComparison,
};
pub use denial::{BridgeAuthorizationDenial, BridgeAuthorizationDenialKind};
pub use evidence::BridgeAuthorizationDecisionEvidence;
pub use installation::BridgeAuthorizationInstallationBatch;
pub use runtime::{BridgeAuthorizationRetentionStop, BridgeAuthorizationRuntime};
pub use worth_signal::facade::{
    SignalAuthorizationDependencyCardinality as BridgeAuthorizationDependencyCardinality,
    SignalAuthorizationPolicyIdentity as BridgeAuthorizationCorrespondenceIdentity,
    SignalAuthorizationRuleDecisionEvidence as BridgeAuthorizationRuleDecisionEvidence,
    SignalAuthorizationRuleEffect as BridgeAuthorizationRuleEffect,
};

#[cfg(test)]
mod tests;
