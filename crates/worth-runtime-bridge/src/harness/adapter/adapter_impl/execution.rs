use super::*;

pub(super) enum HarnessTarget {
    CommittedRoute {
        commit_identity: TruthCommitIdentity,
    },
    HistoricalCommit {
        branch_identity: TruthBranchIdentity,
        commit_identity: TruthCommitIdentity,
    },
    BranchHead {
        branch_identity: TruthBranchIdentity,
    },
}

pub(super) enum HarnessExecution {
    Route {
        result: crate::facade::BridgeRouteResult,
    },
    Historical {
        artifact: crate::facade::LoweredHistoricalEvaluationArtifact,
        record: crate::facade::BridgeCanonicalHistoricalEvaluationRecord,
        explanation: BridgeHistoricalEvaluationExplanation,
    },
}

pub(super) fn execute_historical_request(
    runtime_bridge: &crate::facade::RuntimeBridge,
    declaration: HistoricalEvaluationDeclaration,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Result<HarnessExecution, BridgeHarnessError> {
    let planned = runtime_bridge
        .plan_truth_view_packet(declaration, SnapshotReadPacket::new(vec![]), execution)
        .map_err(|error| {
            BridgeHarnessError::new(format!("bridge historical planning failed: {error}"))
        })?;
    let observation = runtime_bridge
        .materialize_truth_view_observation(planned, execution)
        .map_err(|error| {
            BridgeHarnessError::new(format!("bridge historical materialization failed: {error}"))
        })?;
    let artifact = runtime_bridge.lower_historical_evaluation_artifact(&observation);
    let record = runtime_bridge.canonicalize_historical_evaluation_record(&observation);
    let explanation = runtime_bridge
        .diagnostics()
        .explain_historical_evaluation_record(&record);

    Ok(HarnessExecution::Historical {
        artifact,
        record,
        explanation,
    })
}

pub(super) fn harness_target_from_id(
    target: &BridgeHarnessTargetId,
) -> Result<HarnessTarget, BridgeHarnessError> {
    match target {
        BridgeHarnessTargetId::CommittedRoute { commit_identity } => {
            Ok(HarnessTarget::CommittedRoute {
                commit_identity: commit_identity.clone(),
            })
        }
        BridgeHarnessTargetId::HistoricalCommit {
            branch_identity,
            commit_identity,
        } => Ok(HarnessTarget::HistoricalCommit {
            branch_identity: branch_identity.clone(),
            commit_identity: commit_identity.clone(),
        }),
        BridgeHarnessTargetId::BranchHead { branch_identity } => Ok(HarnessTarget::BranchHead {
            branch_identity: branch_identity.clone(),
        }),
    }
}
