//! Rewind admission reads only the Relational span a step leaves behind.
use worth_execution::ExecutionRequest;
use worth_merge_algebra::custody_gate::{check_aftermath_rewind, check_effect_rewind};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::publication::{CommitTouchRange, CommitTouchRangeOutcome};
use worth_runtime_world::facade::ProductBranchObservation;

use super::custody::refused;
use super::regions::{TouchedRecord, WALKED_COMMITS};
use super::{Denial, WorthQueryPrimaryGraphApplicationRuntime};

/// `base` was admitted on the head's exact first-parent line by World.
/// Complexity: O(touches of the Relational commits in `(base, head]`).
pub(in crate::domain_computation::primary_graph::product_operation) fn admit_rewind<
    Schema: ApplicationSchema,
>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    base: &ProductBranchObservation,
    head: &ProductBranchObservation,
) -> Result<(), Denial> {
    let commit = |point: &ProductBranchObservation| {
        point
            .basis()
            .relational_basis()
            .observation()
            .commit_id()
            .ok_or(Denial::HistoryUnavailable)
    };
    let range = CommitTouchRange {
        after: commit(base)?,
        through: commit(head)?,
        maximum_commits: WALKED_COMMITS.get(),
    };
    let graph = application.inner.runtime.primary_provider_ref().graph_ref();
    let layout = graph.layout_ref();
    graph.with_runtime(execution, |runtime| {
        let mut sent = false;
        let mut aftermath = false;
        let outcome =
            runtime
                .publication()
                .commit_touches()
                .read_span(execution, range, &mut |read| {
                    for touch in read.touches.iter().filter_map(TouchedRecord::of) {
                        if let TouchedRecord::Entity(_, kind) = touch {
                            sent |= layout.sends_external_effect(kind);
                            aftermath |= layout.holds_committed_aftermath(kind);
                        }
                    }
                })?;
        if outcome != CommitTouchRangeOutcome::Whole {
            return Err(Denial::HistoryUnavailable);
        }
        refused(check_aftermath_rewind(true, aftermath))?;
        refused(check_effect_rewind(true, sent))
    })
}
