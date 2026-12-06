//! Readmission of accepted output from the serving workspace's adopted history.

use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableProductBranchReference, RecordedProductBranchReference,
};
use worth_runtime_world::facade::{
    CompositeAncestorSelectionDenial as HistoryDenial, ProductBranchAncestorSelectionDenial,
    ProductBranchObservation, RuntimeWorldObservationPort, RuntimeWorldServiceDenial,
    WorldProgramActivationHistory,
};

pub(super) fn observe(
    originals: &WorldProgramActivationHistory,
    world: &RuntimeWorldObservationPort,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    receiver: &ProductBranchObservation,
    commit: DurableCompositeCommitIdentity,
    branch: &str,
) -> Result<
    Option<ProductBranchObservation>,
    crate::domain_computation::primary_graph::query_obligations::QueryObligationDenial,
> {
    use crate::domain_computation::primary_graph::query_obligations::QueryObligationDenial as Denial;
    let Some(entry) = originals.recorded_entry(commit) else {
        return Ok(None);
    };
    if entry.branch().name() != branch {
        return Ok(None);
    }
    let reference = DurableProductBranchReference::from_recorded(
        entry.branch().clone(),
        entry.incarnation(),
        entry.generation(),
        commit,
    )
    .map_err(|_| Denial::ObligationSubjectMismatch)?;
    match world.observe_original_publication_ancestor(
        execution,
        receiver,
        &RecordedProductBranchReference::Home(reference),
        None,
    ) {
        Ok(ancestor) => Ok(Some(ancestor)),
        Err(RuntimeWorldServiceDenial::Denied(ProductBranchAncestorSelectionDenial::History(
            cause,
        ))) => match cause {
            HistoryDenial::Request(cause) => Err(Denial::Execution(cause)),
            HistoryDenial::NotAncestor
            | HistoryDenial::SourceUnavailable
            | HistoryDenial::RetiredHistoryGap => Ok(None),
            _ => Err(Denial::ObligationSubjectMismatch),
        },
        Err(_) => Err(Denial::ObligationSubjectMismatch),
    }
}
