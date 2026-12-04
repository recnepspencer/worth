//! Building one equivalence case's plan and maintained indexes.
use std::collections::BTreeMap;

use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationPathPlan, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection as Direction,
    RelationalAuthorizationTraversalMode as Mode,
};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::{
    AuthorizationPathMaterializationDefinition, DerivedIndexDefinition, DerivedIndexId,
    DerivedIndexKind, MaterializedPathStep, MaterializedStepDirection, MaterializedStepMode,
};
use worth_relational::facade::runtime::RelationalRuntime;

use super::equivalence::Case;
use super::{named, ENTITY_KIND, RELATION_KIND};

/// The declared depth of the certification closure: above any generated
/// graph, and the depth a materialized case's transitive steps take.
pub(super) const CLOSURE_DEPTH: u32 = 64;

pub(super) fn path_for(
    case: &Case,
    entities: &[EntityId],
    names: &BTreeMap<EntityId, String>,
    (closure, materialization): (Option<DerivedIndexId>, Option<DerivedIndexId>),
) -> RelationalAuthorizationPathPlan {
    let traversals = case.steps.iter().map(|step| {
        let traversal = RelationalAuthorizationTraversal::with_mode(
            RELATION_KIND,
            ENTITY_KIND,
            ENTITY_KIND,
            step.direction,
            step.mode,
        )
        .reading_from(step.side);
        match (closure, step.mode) {
            (Some(index), Mode::Transitive { .. }) => traversal.reading_reachability_index(index),
            _ => traversal,
        }
    });
    let predicates = case
        .predicate
        .iter()
        .map(|(ordinal, entity)| named(*ordinal, &names[&entities[*entity]]));
    let path = RelationalAuthorizationPathPlan::new(traversals, predicates);
    let path = match materialization {
        Some(index) => path.reading_materialization(index),
        None => path,
    };
    match case.pin {
        Some((hops, node)) => path.pin_resource_path(hops, entities[node]),
        None => path,
    }
}

/// A closure over the certification relation, maintained from the first
/// commit on. Its declared ceiling is far above any generated graph.
pub(super) fn install_closure(runtime: &RelationalRuntime) -> DerivedIndexId {
    runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "certification-closure".into(),
            kind: DerivedIndexKind::RelationReachability {
                relation_kind: RELATION_KIND,
                entity_kind: ENTITY_KIND,
                max_depth: CLOSURE_DEPTH,
                max_pairs: 1 << 20,
            },
            branch_scoped: true,
            unique_entity_kind: None,
        })
        .expect("the closure installs")
        .index_id
}

pub(super) fn retire(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    entity: EntityId,
) {
    let commit =
        worth_testkit_relational::ordinary_records::delete_entity(execution, runtime, entity);
    worth_testkit_relational::aspect_storage::publications::release_test_commit_snapshot(
        runtime, &commit,
    );
}

/// A materialization of exactly `case`'s steps, maintained from the first
/// commit on.
pub(super) fn install_materialization(runtime: &RelationalRuntime, case: &Case) -> DerivedIndexId {
    let steps = case
        .steps
        .iter()
        .map(|step| MaterializedPathStep {
            relation_kind: RELATION_KIND,
            direction: match step.direction {
                Direction::Forward => MaterializedStepDirection::Forward,
                Direction::Reverse => MaterializedStepDirection::Reverse,
            },
            from_kind: ENTITY_KIND,
            to_kind: ENTITY_KIND,
            mode: match step.mode {
                Mode::Transitive { include_self, .. } => {
                    MaterializedStepMode::Closure { include_self }
                }
                Mode::Single | Mode::All => MaterializedStepMode::Single,
            },
        })
        .collect();
    runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "certification-path".into(),
            kind: DerivedIndexKind::AuthorizationPathMaterialization(
                AuthorizationPathMaterializationDefinition {
                    principal_kind: ENTITY_KIND,
                    steps,
                    max_pairs: 1 << 20,
                },
            ),
            branch_scoped: true,
            unique_entity_kind: None,
        })
        .expect("the materialization installs")
        .index_id
}
