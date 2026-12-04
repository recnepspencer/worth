//! The target-anchored point check agrees with the forward witness walk on
//! every supported path shape.
//!
//! Every step also carries a random compiled side (cost-chosen, or fixed to
//! either end): re-planning must never change a decision.
//!
//! Each case builds a small random graph in a real runtime (self loops,
//! cycles included), deletes some of its relations and entities, and
//! evaluates one random path. An indexed case installs a maintained
//! reachability closure before the graph is written, answers its transitive
//! steps from it, and must agree with the same path walked live. Two oracles judge the result: an independent model of the forward witness semantics over the
//! same graph (decision and least witness), and the runtime's subject reach,
//! which still enumerates with the forward walk (decision).
use std::collections::BTreeMap;

use proptest::prelude::*;
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationPlan, RelationalAuthorizationPathPlan,
    RelationalAuthorizationSubjectReachPlan, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection as Direction,
    RelationalAuthorizationTraversalMode as Mode, RelationalAuthorizationTraversalSide as Side,
};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::{DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::deny_differential::assert_deny_paths_agree;
use super::witness_model::model_witness;
use super::{
    crowd, current_snapshot, delete_relation, entity, named, relation, relations, ENTITY_KIND,
    RELATION_KIND,
};

#[derive(Clone, Debug)]
pub(super) struct Step {
    pub(super) direction: Direction,
    pub(super) mode: Mode,
    /// The end a compiled plan fixes for this step; any end must decide alike.
    side: Side,
}

#[derive(Clone, Debug)]
pub(super) struct Case {
    entities: usize,
    edges: Vec<(usize, usize, bool)>,
    pub(super) steps: Vec<Step>,
    principal: usize,
    scope: usize,
    pub(super) predicate: Option<(usize, usize)>,
    /// Dead-end neighbours `(node, count, into)` hung on one node, so a
    /// backward (`into`) or forward read of that node overruns the first
    /// edge budget and the other side grows instead: the meet moves off 0.
    crowd: Option<(usize, usize, bool)>,
    /// A pinned resource segment `(hops, node)`: the last `hops` traversals
    /// must end at `node`.
    pub(super) pin: Option<(usize, usize)>,
    /// Answer transitive steps from a maintained reachability closure.
    indexed: bool,
    /// Entities deleted after the graph is written (never the principal or
    /// the scope); their relations stop being live with them.
    retired: Vec<usize>,
}

fn step() -> impl Strategy<Value = Step> {
    let mode = prop_oneof![
        3 => Just(Mode::Single),
        2 => (any::<bool>(), 1_u32..=3).prop_map(|(include_self, max_depth)| Mode::Transitive {
            include_self,
            max_depth,
        }),
        1 => Just(Mode::All),
    ];
    let side = prop_oneof![Just(Side::Probe), Just(Side::Forward), Just(Side::Backward)];
    (any::<bool>(), mode, side).prop_map(|(forward, mode, side)| Step {
        direction: if forward {
            Direction::Forward
        } else {
            Direction::Reverse
        },
        mode,
        side,
    })
}

fn case() -> impl Strategy<Value = Case> {
    (2_usize..=6).prop_flat_map(|entities| {
        (
            Just(entities),
            prop::collection::vec(
                (0..entities, 0..entities, prop::bool::weighted(0.2)),
                0..=12,
            ),
            prop::collection::vec(step(), 1..=3),
            0..entities,
            0..entities,
            prop::option::of((0_usize..=3, 0..entities)),
            prop::option::of((0..entities, 9_usize..=20, any::<bool>())),
            prop::option::of((1_usize..=3, 0..entities)),
            any::<bool>(),
            prop::collection::vec(0..entities, 0..=2),
        )
            .prop_map(
                |(
                    entities,
                    edges,
                    steps,
                    principal,
                    scope,
                    predicate,
                    crowd,
                    pin,
                    indexed,
                    retired,
                )| Case {
                    retired: retired
                        .into_iter()
                        .filter(|node| *node != principal && *node != scope)
                        .collect(),
                    indexed,
                    entities,
                    edges,
                    predicate: predicate.filter(|(ordinal, _)| *ordinal <= steps.len()),
                    pin: pin.map(|(hops, node)| (hops.min(steps.len()), node)),
                    steps,
                    principal,
                    scope,
                    crowd,
                },
            )
    })
}

/// `p -forward*-> x -forward-> scope` with the scope crowded, so forward
/// growth wins the transitive step and the meet lands on the scope.
fn forward_transitive_case(include_self: bool, max_depth: u32, edges: &[(usize, usize)]) -> Case {
    let step = |mode| Step {
        direction: Direction::Forward,
        mode,
        side: Side::Probe,
    };
    Case {
        entities: 4,
        edges: edges
            .iter()
            .map(|(source, target)| (*source, *target, false))
            .collect(),
        steps: vec![
            step(Mode::Transitive {
                include_self,
                max_depth,
            }),
            step(Mode::Single),
        ],
        principal: 0,
        scope: 3,
        predicate: None,
        crowd: Some((3, 30, true)),
        pin: None,
        indexed: false,
        retired: Vec::new(),
    }
}

/// The principal itself, kept by `include_self`, holds the scope directly.
#[test]
fn forward_grown_transitive_step_keeps_the_principal_when_inclusive() {
    // Fewer edges than the crowd holds: the scope's list was never read whole.
    assert!(check(&forward_transitive_case(true, 2, &[(0, 3), (0, 1)])) < 30);
}

/// Only a two-hop closure member holds the scope.
#[test]
fn forward_grown_transitive_step_reaches_its_full_depth() {
    assert!(
        check(&forward_transitive_case(
            false,
            2,
            &[(0, 1), (1, 2), (2, 3)]
        )) < 30
    );
}

/// The principal sits on a two-cycle longer than the step's depth: the
/// closure holds `(p, p)` at distance 2, which an inclusive deny read must
/// not count as unread reach.
#[test]
fn an_inclusive_closure_deny_read_ignores_a_cycle_back_to_its_root() {
    let mut case = forward_transitive_case(true, 1, &[(0, 1), (1, 0)]);
    case.steps.truncate(1);
    case.scope = 1;
    case.crowd = None;
    case.indexed = true;
    assert!(run(&case).1, "the deny differential compared this case");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn anchored_point_check_matches_forward_witness_semantics(case in case()) {
        check(&case);
    }

    /// Every transitive step reads the maintained closure, kept through the
    /// generated relation deletions and entity retirements.
    #[test]
    fn closure_answered_point_check_matches_forward_witness_semantics(
        case in case().prop_map(|case| Case { indexed: true, ..case })
    ) {
        check(&case);
    }
}

/// Evaluate `case` against both oracles; returns the graph edges inspected.
fn check(case: &Case) -> usize {
    run(case).0
}

/// `check`, also reporting whether the deny-path differential compared.
fn run(case: &Case) -> (usize, bool) {
    let host_request = serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let runtime: RelationalRuntime = memory_runtime();
    let closure = case.indexed.then(|| install_closure(&runtime));
    let mut names = BTreeMap::new();
    let entities: Vec<EntityId> = (0..case.entities)
        .map(|ordinal| {
            let name = format!("node-{ordinal}");
            let entity = entity(execution, &runtime, &name);
            names.insert(entity, name);
            entity
        })
        .collect();
    let mut live = Vec::new();
    let mut created = std::collections::BTreeSet::new();
    for (ordinal, (source, target, deleted)) in case.edges.iter().enumerate() {
        let pair = (entities[*source], entities[*target]);
        // One relation of a kind joins an ordered pair at most once.
        if !created.insert(pair) {
            continue;
        }
        let relation = relation(
            execution,
            &runtime,
            &format!("edge-{ordinal}"),
            pair.0,
            pair.1,
        );
        if *deleted {
            delete_relation(execution, &runtime, relation);
        } else {
            live.push(pair);
        }
    }
    if let Some((node, count, into)) = case.crowd {
        let outsiders = crowd(execution, &runtime, "outsider", count);
        let hung: Vec<_> = outsiders
            .iter()
            .map(|outsider| {
                if into {
                    (*outsider, entities[node])
                } else {
                    (entities[node], *outsider)
                }
            })
            .collect();
        relations(execution, &runtime, "outsider-edge", &hung);
        live.extend(hung);
    }
    let mut retired = std::collections::BTreeSet::new();
    for node in &case.retired {
        if retired.insert(entities[*node]) {
            retire(execution, &runtime, entities[*node]);
        }
    }
    live.retain(|(source, target)| !retired.contains(source) && !retired.contains(target));
    let path = path_for(case, &entities, &names, closure);
    let principal = entities[case.principal];
    let scope = entities[case.scope];
    let snapshot = current_snapshot(&runtime);
    let plan = RelationalAuthorizationObservationPlan::try_new(
        snapshot.clone(),
        principal,
        scope,
        ENTITY_KIND,
        ENTITY_KIND,
        [path.clone()],
    )
    .expect("generated path is structurally valid");
    let evidence = runtime
        .observe_authorization(plan, execution)
        .expect("observable");
    let observed = evidence.paths()[0]
        .witness()
        .map(|witness| witness.entities().to_vec());
    assert_eq!(evidence.paths()[0].matched(), observed.is_some());

    let expected = model_witness(case, &entities, &live, &names, principal, scope);
    assert_eq!(observed, expected, "case {case:?}");
    if closure.is_some() {
        // The retained closure reads stamp and re-match at the same snapshot.
        let stamp = runtime
            .capture_authorization_durable_dependencies(&evidence, execution)
            .expect("closure reads fit the stamp");
        assert_eq!(
            stamp.source_revisions_match(&runtime, execution, &snapshot),
            Ok(true),
            "case {case:?}"
        );
    }

    let mut deny_compared = false;
    if closure.is_some() {
        let live_path = path_for(case, &entities, &names, None);
        let at = &snapshot;
        deny_compared =
            assert_deny_paths_agree(execution, &runtime, at, principal, &live_path, &path, case);
    }
    let reach = runtime
        .observe_subject_reach(
            RelationalAuthorizationSubjectReachPlan::try_new(
                snapshot,
                principal,
                ENTITY_KIND,
                ENTITY_KIND,
                [path],
                [],
            )
            .expect("generated path is a valid allow path"),
            execution,
        )
        .expect("subject reach is observable");
    assert_eq!(reach.contains(scope), expected.is_some(), "case {case:?}");
    (evidence.counters().adjacency_edges_inspected, deny_compared)
}

fn path_for(
    case: &Case,
    entities: &[EntityId],
    names: &BTreeMap<EntityId, String>,
    closure: Option<DerivedIndexId>,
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
    match case.pin {
        Some((hops, node)) => path.pin_resource_path(hops, entities[node]),
        None => path,
    }
}

/// A closure over the certification relation, maintained from the first
/// commit on. Its declared ceiling is far above any generated graph.
fn install_closure(runtime: &RelationalRuntime) -> DerivedIndexId {
    runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "certification-closure".into(),
            kind: DerivedIndexKind::RelationReachability {
                relation_kind: RELATION_KIND,
                entity_kind: ENTITY_KIND,
                max_depth: 64,
                max_pairs: 1 << 20,
            },
            branch_scoped: true,
            unique_entity_kind: None,
        })
        .expect("the closure installs")
        .index_id
}

fn retire(execution: &ExecutionRequest<'_, '_>, runtime: &RelationalRuntime, entity: EntityId) {
    let commit =
        worth_testkit_relational::ordinary_records::delete_entity(execution, runtime, entity);
    worth_testkit_relational::aspect_storage::publications::release_test_commit_snapshot(
        runtime, &commit,
    );
}
