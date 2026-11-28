use crate::diagnostics::history::{
    BridgeHistoricalEvaluationCounters, BridgeHistoricalEvaluationFailureClass,
    BridgeHistoricalEvaluationFailureIdentity, BridgeHistoricalEvaluationFailureRecord,
};
use crate::diagnostics::BridgeDiagnosticsFacade;
use crate::identity::BridgeIdentityEvidence;

use super::super::digest_basis::retained_truth_label_part;
use super::super::digest_basis::{
    compose_retained_causal_mapping_evidence_identity,
    compose_retained_causal_mapping_evidence_identity_for_basis,
    retained_mapping_bridge_identity_part, retained_mapping_evidence_part,
    retained_mapping_shape_part, RetainedCausalMappingDigestArtifact,
    RetainedCausalMappingDigestBasis,
};

pub(crate) fn historical_evaluation_failure_record_digest(
    facade: &BridgeDiagnosticsFacade,
    reference_identity: &BridgeIdentityEvidence,
) -> Result<
    Option<BridgeIdentityEvidence>,
    crate::diagnostics::causal_envelope::BridgeCausalDigestRefusal,
> {
    facade
        .historical_failure_for_identity(
            &BridgeHistoricalEvaluationFailureIdentity::from_reference_evidence(
                reference_identity.revalidate_bridge_retained_reference(),
            ),
        )
        .map(|record| historical_evaluation_failure_digest(&record))
        .transpose()
}

pub(crate) fn historical_evaluation_failure_digest(
    record: &BridgeHistoricalEvaluationFailureRecord,
) -> Result<BridgeIdentityEvidence, crate::diagnostics::causal_envelope::BridgeCausalDigestRefusal>
{
    let commit_identity = record
        .commit_identity()
        .map(|identity| retained_truth_label_part(identity.canonical_label()))
        .unwrap_or_else(|| retained_mapping_shape_part("none"));
    let snapshot_identity = record
        .snapshot_identity()
        .map(|identity| retained_truth_label_part(identity.canonical_label()))
        .unwrap_or_else(|| retained_mapping_shape_part("none"));
    let counters_digest = historical_evaluation_counters_digest(record.counters())?;
    compose_retained_causal_mapping_evidence_identity(
        RetainedCausalMappingDigestArtifact::HistoricalEvaluationFailureRecord,
        &[
            retained_mapping_bridge_identity_part(record.failure_identity()),
            retained_mapping_bridge_identity_part(record.declaration_identity()),
            retained_mapping_bridge_identity_part(record.selector_identity()),
            retained_truth_label_part(record.branch_identity().canonical_label()),
            commit_identity,
            snapshot_identity,
            retained_mapping_shape_part(historical_failure_class_label(record.failure_class())),
            retained_mapping_shape_part(record.detail()),
            retained_mapping_evidence_part(counters_digest),
        ],
    )
}

fn historical_failure_class_label(value: BridgeHistoricalEvaluationFailureClass) -> &'static str {
    match value {
        BridgeHistoricalEvaluationFailureClass::ExecutionDenied(denial) => denial.label(),
        BridgeHistoricalEvaluationFailureClass::UnsupportedTruthViewSelector => {
            "unsupported-truth-view-selector"
        }
        BridgeHistoricalEvaluationFailureClass::TruthViewUnavailable => "truth-view-unavailable",
        BridgeHistoricalEvaluationFailureClass::RejectedBranchMismatch => {
            "rejected-branch-mismatch"
        }
        BridgeHistoricalEvaluationFailureClass::RejectedSnapshotMismatch => {
            "rejected-snapshot-mismatch"
        }
        BridgeHistoricalEvaluationFailureClass::RejectedHistoricalResolutionFailure => {
            "rejected-historical-resolution-failure"
        }
        BridgeHistoricalEvaluationFailureClass::HistoricalReplayMismatch => {
            "historical-replay-mismatch"
        }
        BridgeHistoricalEvaluationFailureClass::UnresolvedTruthViewPolicyConflict => {
            "unresolved-truth-view-policy-conflict"
        }
    }
}

fn historical_evaluation_counters_digest(
    counters: &BridgeHistoricalEvaluationCounters,
) -> Result<BridgeIdentityEvidence, crate::diagnostics::causal_envelope::BridgeCausalDigestRefusal>
{
    let counter_basis = RetainedCausalMappingDigestBasis::from_counter_usizes([
        counters.truth_view_selector_count(),
        counters.historical_truth_view_count(),
        counters.branch_truth_view_count(),
        counters.planned_truth_view_packet_count(),
        counters.resolved_truth_view_policy_count(),
        counters.materialized_truth_view_count(),
        counters.truth_view_unavailable_count(),
        counters.truth_view_branch_mismatch_count(),
        counters.truth_view_snapshot_mismatch_count(),
        counters.historical_replay_mismatch_count(),
        counters.branch_local_evaluation_count(),
        counters.truth_view_decision_log_count(),
        counters.selector_width(),
        counters.branch_width(),
        counters.direct_snapshot_materialization_count(),
        counters.commit_envelope_materialization_count(),
        counters.branch_head_materialization_count(),
    ]);
    compose_retained_causal_mapping_evidence_identity_for_basis(
        RetainedCausalMappingDigestArtifact::HistoricalEvaluationCounters,
        &counter_basis,
    )
}
