//! What moving a branch head back over its own commits must not pass: a commit
//! that sent an external effect, or holds committed aftermath. The verified
//! gates in `worth_merge_algebra::custody_gate` decide, on the same touches a
//! revert of those commits reads.
use worth_execution::ExecutionRequest;
use worth_merge_algebra::custody_gate::{check_aftermath_rewind, check_effect_rewind};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::ProductBranchObservation;

use super::custody::refused;
use super::derived_touches::DerivedTouches;
use super::disclosure::Projection;
use super::emergency_elevation::ElevationKinds;
use super::regions::{CommitTouches, MergeRegions, TouchReader, TouchedRecords};
use super::{Denial, WorthQueryPrimaryGraphApplicationRuntime};
use crate::domain_computation::primary_graph::home_world_management::home_world_ports;

/// Admit moving `head` back to `base`, a first-parent ancestor of it.
///
/// Complexity: O(touches of the commits in `(base, head]`), independent of
/// the history behind `base`.
pub(in crate::domain_computation::primary_graph::product_operation) fn admit_rewind<
    Schema: ApplicationSchema,
>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    base: &ProductBranchObservation,
    head: &ProductBranchObservation,
) -> Result<(), Denial> {
    let port = home_world_ports(application).branch_port();
    let regions = MergeRegions::find(&port, execution, base, head)?;
    let elevation = ElevationKinds::installed(application);
    let graph = application.inner.runtime.primary_provider_ref().graph_ref();
    let layout = graph.layout_ref();
    graph.with_runtime(execution, |runtime| {
        let reader = TouchReader {
            runtime,
            execution,
            layout: &layout,
            shown: &Projection::Whole,
            elevation: &elevation,
            guard_transfer: false,
            derived: DerivedTouches::Refused,
        };
        let mut touches = CommitTouches::default();
        let mut undone = TouchedRecords::default();
        for range in regions.source_ranges() {
            undone.extend(&touches.read(reader, range)?);
        }
        refused(check_aftermath_rewind(
            true,
            undone.holds_committed_aftermath,
        ))?;
        refused(check_effect_rewind(true, undone.sends_external_effect))
    })
}
