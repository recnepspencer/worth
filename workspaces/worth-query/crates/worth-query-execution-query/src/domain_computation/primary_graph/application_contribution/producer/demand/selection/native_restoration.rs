//! The actual Native correction supplies prior custody for a recreated owning scope.
use super::*;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

pub fn native_denial(
    error: worth_relational::facade::mvcc::TransactionCommitError,
) -> WorthQueryOutputDemandDenial {
    use crate::domain_computation::primary_graph::{
        WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitOutcome,
    };
    use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage;
    let denied = WorthQueryApplicationCommitDenial::invariant_execution_denied(WorthQueryApplicationCommitDenialStage::InvariantExecution,
        crate::domain_computation::primary_graph::provider::invariant_execution_failure::map_validation_failure(error));
    match super::super::super::execution::commit_receipt(
        "Native restored producer prior",
        WorthQueryApplicationCommitOutcome::Denied(denied),
    ) {
        Err(failure) => failure,
        Ok(_) => unreachable!("an original Native refusal cannot issue a producer receipt"),
    }
}
fn transport_denial(
    error: crate::domain_computation::primary_graph::application_checkpoint::CheckpointDecodeDenial,
    source: worth_relational::facade::identity::EntityId,
) -> WorthQueryOutputDemandDenial {
    use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphInstallationDenialKind as Kind;
    let error = error.into_installation_denial();
    let kind = match error.kind() {
        Kind::ExecutionDenied { kind } => WorthQueryOutputDemandDenialKind::SourceQueryExecution(
            crate::domain_computation::primary_graph::WorthQueryApplicationOneShotDenialKind::ExecutionRequest(kind)),
        Kind::ExecutionControlStopped { kind: crate::domain_computation::WorthQueryProviderSessionControlStopKind::Cancelled } => WorthQueryOutputDemandDenialKind::Cancelled,
        Kind::ExecutionControlStopped { kind: crate::domain_computation::WorthQueryProviderSessionControlStopKind::TimedOut } => WorthQueryOutputDemandDenialKind::TimedOut,
        _ => WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
    };
    WorthQueryOutputDemandDenial::new(
        kind,
        format!("Native restored producer prior {source:?}: {error:?}"),
    )
}

mod coordination;
