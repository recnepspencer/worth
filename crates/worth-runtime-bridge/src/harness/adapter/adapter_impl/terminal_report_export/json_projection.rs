use std::collections::BTreeMap;

use serde_json::json;

use super::super::execution::HarnessExecution;
use crate::harness::adapter::terminal_report_export::route_record_json;

pub(in crate::harness::adapter::adapter_impl) fn execution_summary_json(
    execution: &HarnessExecution,
) -> serde_json::Value {
    match execution {
        HarnessExecution::Route { result } => json!({
            "route_identity": result.result_summary().route_identity().as_str(),
            "invalidation_identity": result.result_summary().invalidation_identity().as_str(),
            "subscription_slice_identity": result.result_summary().subscription_slice_identity().as_str(),
            "snapshot_identity": result.result_summary().snapshot_identity().canonical_label(),
            "subscription_slice_count": result.result_summary().subscription_slice_count(),
            "delivered_target_count": result.result_summary().delivered_target_count(),
        }),
        HarnessExecution::Historical {
            artifact,
            record,
            explanation,
        } => json!({
            "historical_artifact_identity": artifact.artifact_identity().as_str(),
            "historical_record_identity": record.record_identity().as_str(),
            "declaration_identity": record.declaration().declaration_identity().as_str(),
            "snapshot_identity": explanation.snapshot_identity().canonical_label(),
            "branch_identity": explanation.branch_identity().canonical_label(),
            "commit_identity": explanation
                .commit_identity()
                .map(|identity| identity.canonical_label()),
            "materialization_path": format!("{:?}", explanation.materialization_path()),
            "selector_width": record.counters().selector_width(),
            "branch_width": record.counters().branch_width(),
        }),
    }
}

pub(in crate::harness::adapter::adapter_impl) fn execution_extensions_json(
    execution: &HarnessExecution,
    runtime_bridge: &crate::facade::RuntimeBridge,
) -> BTreeMap<String, serde_json::Value> {
    match execution {
        HarnessExecution::Route { result } => {
            route_execution_extensions_json(result, runtime_bridge)
        }
        HarnessExecution::Historical {
            artifact,
            record,
            explanation,
        } => BTreeMap::from([(
            "bridge_historical_evaluation_record".to_string(),
            json!({
                "artifact_identity": artifact.artifact_identity().as_str(),
                "artifact_digest": artifact.digest(),
                "record_identity": record.record_identity().as_str(),
                "decision_log_identity": record.decision_log().decision_log_identity().as_str(),
                "declaration_identity": record.declaration().declaration_identity().as_str(),
                "snapshot_identity": explanation.snapshot_identity().canonical_label(),
                "branch_identity": explanation.branch_identity().canonical_label(),
                "commit_identity": explanation
                    .commit_identity()
                    .map(|identity| identity.canonical_label()),
                "materialization_path": format!("{:?}", explanation.materialization_path()),
                "counters": {
                    "truth_view_selector_count": record.counters().truth_view_selector_count(),
                    "historical_truth_view_count": record.counters().historical_truth_view_count(),
                    "branch_truth_view_count": record.counters().branch_truth_view_count(),
                    "planned_truth_view_packet_count": record.counters().planned_truth_view_packet_count(),
                    "resolved_truth_view_policy_count": record.counters().resolved_truth_view_policy_count(),
                    "materialized_truth_view_count": record.counters().materialized_truth_view_count(),
                    "truth_view_unavailable_count": record.counters().truth_view_unavailable_count(),
                    "truth_view_branch_mismatch_count": record.counters().truth_view_branch_mismatch_count(),
                    "truth_view_snapshot_mismatch_count": record.counters().truth_view_snapshot_mismatch_count(),
                    "historical_replay_mismatch_count": record.counters().historical_replay_mismatch_count(),
                    "branch_local_evaluation_count": record.counters().branch_local_evaluation_count(),
                    "truth_view_decision_log_count": record.counters().truth_view_decision_log_count(),
                    "selector_width": record.counters().selector_width(),
                    "branch_width": record.counters().branch_width(),
                    "direct_snapshot_materialization_count": record.counters().direct_snapshot_materialization_count(),
                    "commit_envelope_materialization_count": record.counters().commit_envelope_materialization_count(),
                    "branch_head_materialization_count": record.counters().branch_head_materialization_count(),
                },
            }),
        )]),
    }
}

fn route_execution_extensions_json(
    result: &crate::facade::BridgeRouteResult,
    runtime_bridge: &crate::facade::RuntimeBridge,
) -> BTreeMap<String, serde_json::Value> {
    BTreeMap::from([
        (
            "bridge_delivery_receipt".to_string(),
            json!({
                "delivered_target_count": result.receipt().delivered_target_count(),
                "snapshot_identity": result.receipt().snapshot_identity().canonical_label(),
            }),
        ),
        (
            "bridge_route_record".to_string(),
            runtime_bridge
                .diagnostics()
                .last_route_record()
                .map(route_record_json)
                .unwrap_or_else(|| json!(null)),
        ),
    ])
}
