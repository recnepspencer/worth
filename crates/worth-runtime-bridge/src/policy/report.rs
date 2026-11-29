use std::sync::Arc;

use crate::canonical_digest::canonical_digest;
use crate::facade::RuntimeBridge;

use super::{
    BridgeDiagnosticsTier, BridgeExecutionPolicyClass, BridgeRuntimePolicy, BridgeRuntimePosture,
};

/// The policy installed by the runtime's builder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgePolicyProvenanceReportRow {
    policy: BridgeRuntimePolicy,
}

impl BridgePolicyProvenanceReportRow {
    pub fn label(&self) -> &str {
        "runtime baseline"
    }

    pub fn execution_class(&self) -> BridgeExecutionPolicyClass {
        self.policy.execution().execution_class()
    }

    pub fn diagnostics_tier(&self) -> BridgeDiagnosticsTier {
        self.policy.diagnostics_tier()
    }

    pub fn route_artifacts(&self) -> bool {
        self.policy.record_route_artifacts()
    }

    pub fn retention_budget(&self) -> super::BridgeDiagnosticsRetentionBudget {
        self.policy.retention_budget()
    }

    pub fn replay_artifacts(&self) -> bool {
        self.policy.allow_replay_artifacts()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgePolicyProvenanceReport {
    rows: [BridgePolicyProvenanceReportRow; 1],
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgePolicyProvenanceReport {
    pub fn runtime_posture(&self) -> Option<BridgeRuntimePosture> {
        Some(self.rows[0].policy.execution().posture())
    }

    pub fn rows(&self) -> &[BridgePolicyProvenanceReportRow] {
        &self.rows
    }

    pub fn canonical_basis(&self) -> &str {
        &self.canonical_basis
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }
}

impl RuntimeBridge {
    /// Reports the policy currently installed on this runtime.
    pub fn runtime_policy_provenance_report(&self) -> BridgePolicyProvenanceReport {
        let policy = *self.policy();
        let basis = format!(
            "bridge-runtime-policy|posture={:?}|execution={:?}|diagnostics={:?}|route-artifacts={}|replay-artifacts={}|route-record-limit={}|failure-record-limit={}",
            policy.execution().posture(),
            policy.execution().execution_class(),
            policy.diagnostics_tier(),
            policy.record_route_artifacts(),
            policy.allow_replay_artifacts(),
            policy.retention_budget().route_record_limit(),
            policy.retention_budget().failure_record_limit(),
        );
        let digest = canonical_digest(&basis).for_domain("bridge-policy-provenance-report");
        BridgePolicyProvenanceReport {
            rows: [BridgePolicyProvenanceReportRow { policy }],
            canonical_basis: basis.into(),
            digest: digest.into(),
        }
    }
}
