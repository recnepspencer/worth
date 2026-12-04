//! A materialized check's work follows the scope's ancestry and the cheaper
//! side of each hop, never the principal's reach.
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::RelationalAuthorizationObservationCounters as Counters;
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::super::point_check::{current_snapshot, entities, relation};
use super::materialized::{install, judge};

/// A denied check reads one stored pair whatever the reach; an allowed one
/// reads the same materialization entries at one and ten times the reach.
#[test]
fn materialized_check_work_is_equal_at_one_and_ten_times_the_reach() {
    let work = |fan_out: usize| -> (Counters, Counters) {
        let host = serial_request();
        let execution = &ExecutionRequest::serial(&host);
        let runtime = memory_runtime();
        let indexes = install(&runtime, 1 << 20);
        let [p, root, outsider] = entities(execution, &runtime, "w", 3)[..] else {
            unreachable!("three entities")
        };
        relation(execution, &runtime, "proot", p, root);
        let leaves = entities(execution, &runtime, "leaf", fan_out);
        let mut scope = root;
        for (ordinal, leaf) in leaves.iter().enumerate() {
            relation(execution, &runtime, &format!("r{ordinal}"), root, *leaf);
            scope = *leaf;
        }
        let snapshot = current_snapshot(&runtime);
        let denied = judge(execution, &runtime, &snapshot, (p, outsider), Some(indexes));
        let allowed = judge(execution, &runtime, &snapshot, (p, scope), Some(indexes));
        assert!(denied.witness.is_none() && allowed.witness.is_some());
        (denied.counters, allowed.counters)
    };
    let (small_denied, small_allowed) = work(10);
    let (large_denied, large_allowed) = work(100);
    assert_eq!(small_denied, large_denied, "a denial reads one pair");
    assert_eq!(small_denied.reachability_pairs_probed, 1);
    assert_eq!(small_denied.adjacency_edges_inspected, 0);
    let allowed_work = |counters: Counters| {
        (
            counters.reachability_entries_read,
            counters.adjacency_edges_inspected,
            counters.relation_records_inspected,
        )
    };
    assert_eq!(
        allowed_work(small_allowed),
        allowed_work(large_allowed),
        "the witness reads the scope's ancestry and the cheaper side of each hop, not the reach"
    );
}

/// Registration refuses a path definition that cannot be maintained: no
/// step, a step that does not start where the previous one ends, a closure
/// that leaves its kind, more than 16 steps, or no admissible pair.
#[test]
fn an_invalid_path_definition_is_refused_at_registration() {
    use super::super::point_check::{ENTITY_KIND, RELATION_KIND};
    use worth_relational::facade::indexes::{
        AuthorizationPathMaterializationDefinition as Definition, DerivedIndexDefinition,
        DerivedIndexId, DerivedIndexKind, DerivedIndexRegistrationDenial, MaterializedPathStep,
        MaterializedStepDirection, MaterializedStepMode,
    };
    let runtime = memory_runtime();
    let step = |from_kind, mode| MaterializedPathStep {
        relation_kind: RELATION_KIND,
        direction: MaterializedStepDirection::Forward,
        from_kind,
        to_kind: ENTITY_KIND,
        mode,
    };
    let other = worth_relational::facade::identity::KindId(ENTITY_KIND.0 + 1_000);
    let register = |steps: Vec<MaterializedPathStep>, max_pairs| {
        runtime.index_authority().register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "invalid-path".into(),
            kind: DerivedIndexKind::AuthorizationPathMaterialization(Definition {
                principal_kind: ENTITY_KIND,
                steps,
                max_pairs,
            }),
            branch_scoped: true,
            unique_entity_kind: None,
        })
    };
    let leaving = MaterializedPathStep {
        to_kind: other,
        ..step(
            ENTITY_KIND,
            MaterializedStepMode::Closure {
                include_self: false,
            },
        )
    };
    for (steps, max_pairs) in [
        (Vec::new(), 10),
        (vec![step(other, MaterializedStepMode::Single)], 10),
        (vec![leaving], 10),
        (
            vec![step(ENTITY_KIND, MaterializedStepMode::Single); 17],
            10,
        ),
        (vec![step(ENTITY_KIND, MaterializedStepMode::Single)], 0),
    ] {
        assert_eq!(
            register(steps, max_pairs).map(|_| ()),
            Err(DerivedIndexRegistrationDenial::InvalidPathMaterialization)
        );
    }
    assert!(register(
        vec![step(
            ENTITY_KIND,
            MaterializedStepMode::Closure { include_self: true }
        )],
        10
    )
    .is_ok());
}
