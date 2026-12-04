//! Maintained reachability closures (#777 layer 2): kept in the edges' own
//! commit, refused past their declaration, versioned with every root, and
//! read by authorization in place of a live walk.
//!
//! Every world is a real runtime over the shared certification schema
//! (entity kind 1, relation kind 2) with one closure over relation kind 2.
//! The oracle for a closure-answered decision is the same path walked live
//! at the same snapshot: the two must agree on every judged pair.
mod bounded_work;
mod freshness;
mod history;
mod maintenance;
mod materialized;
mod materialized_history;
mod materialized_work;
mod over_budget;

use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationCounters, RelationalAuthorizationObservationPlan,
    RelationalAuthorizationPathPlan, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection, RelationalAuthorizationTraversalMode,
};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::{DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

use super::point_check::{ENTITY_KIND, RELATION_KIND};

fn install_closure(runtime: &RelationalRuntime, max_depth: u32, max_pairs: u64) -> DerivedIndexId {
    runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "certification-closure".into(),
            kind: DerivedIndexKind::RelationReachability {
                relation_kind: RELATION_KIND,
                entity_kind: ENTITY_KIND,
                max_depth,
                max_pairs,
            },
            branch_scoped: true,
            unique_entity_kind: None,
        })
        .expect("the closure installs")
        .index_id
}

/// `principal -forward^(1..=depth)-> scope`, optionally read from `closure`.
fn reach_path(depth: u32, closure: Option<DerivedIndexId>) -> RelationalAuthorizationPathPlan {
    let traversal = RelationalAuthorizationTraversal::with_mode(
        RELATION_KIND,
        ENTITY_KIND,
        ENTITY_KIND,
        RelationalAuthorizationTraversalDirection::Forward,
        RelationalAuthorizationTraversalMode::Transitive {
            include_self: false,
            max_depth: depth,
        },
    );
    let traversal = match closure {
        Some(index) => traversal.reading_reachability_index(index),
        None => traversal,
    };
    RelationalAuthorizationPathPlan::new([traversal], [])
}

struct Judged {
    allowed: bool,
    counters: RelationalAuthorizationObservationCounters,
}

fn judge(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    (principal, scope): (EntityId, EntityId),
    path: RelationalAuthorizationPathPlan,
) -> Judged {
    let plan = RelationalAuthorizationObservationPlan::try_new(
        snapshot.clone(),
        principal,
        scope,
        ENTITY_KIND,
        ENTITY_KIND,
        [path],
    )
    .expect("a valid reach path");
    let evidence = runtime
        .observe_authorization(plan, execution)
        .expect("observable");
    Judged {
        allowed: evidence.paths()[0].matched(),
        counters: evidence.counters(),
    }
}

/// The closure-answered decision, after checking it against the live walk.
/// Panics when the closure was not read: a silent live fallback would make
/// the closure's own maintenance untested.
fn closure_allows(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    pair: (EntityId, EntityId),
    closure: DerivedIndexId,
) -> bool {
    let indexed = judge(
        execution,
        runtime,
        snapshot,
        pair,
        reach_path(64, Some(closure)),
    );
    let live = judge(execution, runtime, snapshot, pair, reach_path(64, None));
    assert_eq!(
        indexed.allowed, live.allowed,
        "closure and live walk disagree on {pair:?}"
    );
    assert!(
        indexed.counters.reachability_ranges_read + indexed.counters.reachability_pairs_probed > 0,
        "the decision on {pair:?} did not read the closure"
    );
    indexed.allowed
}
