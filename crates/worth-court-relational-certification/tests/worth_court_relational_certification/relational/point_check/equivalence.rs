//! The target-anchored point check agrees with the forward witness walk on
//! every supported path shape.
//!
//! Each case builds a small random graph in a real runtime (self loops,
//! cycles included), deletes some of its relations, and evaluates one random
//! path. Two oracles judge the result: an independent model of the forward witness semantics over the
//! same graph (decision and least witness), and the runtime's subject reach,
//! which still enumerates with the forward walk (decision).
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use proptest::prelude::*;
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationPlan, RelationalAuthorizationPathPlan,
    RelationalAuthorizationSubjectReachPlan, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection as Direction,
    RelationalAuthorizationTraversalMode as Mode,
};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::{
    crowd, current_snapshot, delete_relation, entity, named, relation, relations, ENTITY_KIND,
    RELATION_KIND,
};

#[derive(Clone, Debug)]
struct Step {
    direction: Direction,
    mode: Mode,
}

#[derive(Clone, Debug)]
struct Case {
    entities: usize,
    edges: Vec<(usize, usize, bool)>,
    steps: Vec<Step>,
    principal: usize,
    scope: usize,
    predicate: Option<(usize, usize)>,
    /// Dead-end neighbours `(node, count, into)` hung on one node, so a
    /// backward (`into`) or forward read of that node overruns the first
    /// edge budget and the other side grows instead: the meet moves off 0.
    crowd: Option<(usize, usize, bool)>,
    /// A pinned resource segment `(hops, node)`: the last `hops` traversals
    /// must end at `node`.
    pin: Option<(usize, usize)>,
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
    (any::<bool>(), mode).prop_map(|(forward, mode)| Step {
        direction: if forward {
            Direction::Forward
        } else {
            Direction::Reverse
        },
        mode,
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
        )
            .prop_map(
                |(entities, edges, steps, principal, scope, predicate, crowd, pin)| Case {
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

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn anchored_point_check_matches_forward_witness_semantics(case in case()) {
        check(&case);
    }
}

/// Evaluate `case` against both oracles; returns the graph edges inspected.
fn check(case: &Case) -> usize {
    let host_request = serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let runtime: RelationalRuntime = memory_runtime();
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
    let path = path_for(case, &entities, &names);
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
    evidence.counters().adjacency_edges_inspected
}

fn path_for(
    case: &Case,
    entities: &[EntityId],
    names: &BTreeMap<EntityId, String>,
) -> RelationalAuthorizationPathPlan {
    let traversals = case.steps.iter().map(|step| {
        RelationalAuthorizationTraversal::with_mode(
            RELATION_KIND,
            ENTITY_KIND,
            ENTITY_KIND,
            step.direction,
            step.mode,
        )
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

/// The forward witness walk, written over the generated graph alone.
fn model_witness(
    case: &Case,
    entities: &[EntityId],
    live: &[(EntityId, EntityId)],
    names: &BTreeMap<EntityId, String>,
    principal: EntityId,
    scope: EntityId,
) -> Option<Vec<EntityId>> {
    let neighbours = |entity: EntityId, direction: Direction| -> BTreeSet<EntityId> {
        live.iter()
            .filter_map(|(source, target)| match direction {
                Direction::Forward if *source == entity => Some(*target),
                Direction::Reverse if *target == entity => Some(*source),
                _ => None,
            })
            .collect()
    };
    let inverse = |direction: Direction| match direction {
        Direction::Forward => Direction::Reverse,
        Direction::Reverse => Direction::Forward,
    };
    let keep = |ordinal: usize, frontier: &mut BTreeSet<Vec<EntityId>>| {
        if let Some((at, entity)) = case.predicate {
            if at == ordinal {
                let expected = &names[&entities[entity]];
                // Outsiders carry their own names, never a node name.
                frontier.retain(|witness| names.get(witness.last().unwrap()) == Some(expected));
            }
        }
    };
    let mut frontier = BTreeSet::from([vec![principal]]);
    keep(0, &mut frontier);
    for (index, step) in case.steps.iter().enumerate() {
        let mut next = BTreeSet::new();
        match step.mode {
            Mode::Single => {
                for witness in &frontier {
                    for entity in neighbours(*witness.last().unwrap(), step.direction) {
                        next.insert([witness.clone(), vec![entity]].concat());
                    }
                }
            }
            Mode::Transitive {
                include_self,
                max_depth,
            } => {
                for witness in &frontier {
                    let start = *witness.last().unwrap();
                    let mut emitted = BTreeSet::new();
                    if include_self {
                        emitted.insert(start);
                    }
                    let mut expanded = BTreeSet::from([start]);
                    let mut queue = VecDeque::from([(start, 0)]);
                    while let Some((current, depth)) = queue.pop_front() {
                        if depth >= max_depth {
                            continue;
                        }
                        for entity in neighbours(current, step.direction) {
                            emitted.insert(entity);
                            if depth + 1 < max_depth && expanded.insert(entity) {
                                queue.push_back((entity, depth + 1));
                            }
                        }
                    }
                    for entity in emitted {
                        next.insert([witness.clone(), vec![entity]].concat());
                    }
                }
            }
            Mode::All => {
                let mut reached: BTreeMap<EntityId, &Vec<EntityId>> = BTreeMap::new();
                for witness in &frontier {
                    reached.entry(*witness.last().unwrap()).or_insert(witness);
                }
                let candidates: BTreeSet<_> = reached
                    .keys()
                    .flat_map(|entity| neighbours(*entity, step.direction))
                    .collect();
                for candidate in candidates {
                    let predecessors = neighbours(candidate, inverse(step.direction));
                    if let Some(first) = predecessors.first() {
                        if predecessors
                            .iter()
                            .all(|entity| reached.contains_key(entity))
                        {
                            next.insert([reached[first].clone(), vec![candidate]].concat());
                        }
                    }
                }
            }
        }
        frontier = next;
        keep(index + 1, &mut frontier);
    }
    if let Some((_, node)) = case.pin {
        frontier.retain(|witness| *witness.last().unwrap() == entities[node]);
    }
    frontier
        .into_iter()
        .find(|witness| *witness.last().unwrap() == scope)
}
