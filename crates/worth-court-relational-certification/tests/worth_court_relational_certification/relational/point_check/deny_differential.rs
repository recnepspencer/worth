//! A closure-answered deny path saturates exactly as the live walk does.
//!
//! A deny path must read its whole bounded reach, so both evaluators refuse
//! when the graph runs past a step's depth. The closure stores distances
//! beyond the step's depth (up to its own declared depth), so its read must
//! skip what the live walk would never visit as new, such as an included
//! root reached again around a cycle.
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationPathPlan, RelationalAuthorizationSubjectReachPlan,
};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

use super::ENTITY_KIND;

/// Subject reach with `deny` subtracted from the live allow path, once with
/// the closure-answered deny path and once with the same path walked live:
/// the scopes, or the refusal, agree. Returns whether a comparison ran (a
/// path shape a deny path may not take is refused by plan validation in
/// both forms, and there is nothing to compare).
pub(super) fn assert_deny_paths_agree(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    principal: EntityId,
    live: &RelationalAuthorizationPathPlan,
    indexed: &RelationalAuthorizationPathPlan,
    case: &dyn std::fmt::Debug,
) -> bool {
    let reach = |deny: &RelationalAuthorizationPathPlan| {
        let plan = RelationalAuthorizationSubjectReachPlan::try_new(
            snapshot.clone(),
            principal,
            ENTITY_KIND,
            ENTITY_KIND,
            [live.clone()],
            [deny.clone()],
        )
        .ok()?;
        Some(
            runtime
                .observe_subject_reach(plan, execution)
                .map(|reach| reach.scopes().clone()),
        )
    };
    let (indexed, live) = (reach(indexed), reach(live));
    assert_eq!(indexed, live, "deny differential: {case:?}");
    indexed.is_some()
}
