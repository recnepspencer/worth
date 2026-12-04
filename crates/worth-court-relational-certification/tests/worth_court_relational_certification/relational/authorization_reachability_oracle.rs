//! Differential oracle court for relational authorization reachability.
//!
//! Generates deterministic random directed graphs (with cycles, self-loops,
//! diamonds, and isolated nodes) and proves 100% agreement between:
//! 1. an independent brute-force set-theoretic reference oracle,
//! 2. point-by-point `observe_authorization`, and
//! 3. single-pass `observe_subject_reach` (`AcyclicMemoized` & `FixedPointTabulated`).
use std::collections::BTreeSet;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::PortableRecordAspectPatch;
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationPlan, RelationalAuthorizationPathPlan,
    RelationalAuthorizationSubjectReachPlan, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection as Direction,
    RelationalAuthorizationTraversalMode as Mode,
};
use worth_relational::facade::identity::{EntityId, KindId, PartitionId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{
    CreateIntent, EntityReference, MutationIntent, RelationAspectCreateIntent, WorkerIntentBatch,
};
use worth_testkit_relational::aspect_storage::publications::{
    begin_main_transaction, release_test_commit_snapshot,
};
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::ordinary_records::create_entity;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

const ENTITY_KIND: KindId = KindId(1);
const RELATION_KIND: KindId = KindId(2);

#[derive(Clone, Copy)]
enum OracleStep {
    Single(Direction),
    Transitive {
        direction: Direction,
        include_self: bool,
        max_depth: u32,
    },
    All(Direction),
}

impl OracleStep {
    fn to_traversal(self) -> RelationalAuthorizationTraversal {
        match self {
            Self::Single(dir) => {
                RelationalAuthorizationTraversal::new(RELATION_KIND, ENTITY_KIND, ENTITY_KIND, dir)
            }
            Self::Transitive {
                direction,
                include_self,
                max_depth,
            } => RelationalAuthorizationTraversal::with_mode(
                RELATION_KIND,
                ENTITY_KIND,
                ENTITY_KIND,
                direction,
                Mode::Transitive {
                    include_self,
                    max_depth,
                },
            ),
            Self::All(dir) => RelationalAuthorizationTraversal::with_mode(
                RELATION_KIND,
                ENTITY_KIND,
                ENTITY_KIND,
                dir,
                Mode::All,
            ),
        }
    }
}

fn oracle_edges_for(dir: Direction, edges: &[(usize, usize)]) -> Vec<(usize, usize)> {
    match dir {
        Direction::Forward => edges.to_vec(),
        Direction::Reverse => edges.iter().map(|&(a, b)| (b, a)).collect(),
    }
}

fn oracle_step(
    step: OracleStep,
    frontier: &BTreeSet<usize>,
    n: usize,
    edges: &[(usize, usize)],
) -> BTreeSet<usize> {
    match step {
        OracleStep::Single(dir) => {
            let directed = oracle_edges_for(dir, edges);
            directed
                .into_iter()
                .filter(|(a, _)| frontier.contains(a))
                .map(|(_, b)| b)
                .collect()
        }
        OracleStep::Transitive {
            direction,
            include_self,
            max_depth,
        } => {
            let directed = oracle_edges_for(direction, edges);
            let mut out = BTreeSet::new();
            for &start in frontier {
                let mut reached = BTreeSet::new();
                if include_self {
                    reached.insert(start);
                }
                let mut layer = BTreeSet::from([start]);
                for _ in 0..max_depth {
                    let mut next = BTreeSet::new();
                    for &(a, b) in &directed {
                        if layer.contains(&a) {
                            reached.insert(b);
                            next.insert(b);
                        }
                    }
                    layer = next;
                    if layer.is_empty() {
                        break;
                    }
                }
                out.extend(reached);
            }
            out
        }
        OracleStep::All(dir) => {
            let directed = oracle_edges_for(dir, edges);
            let mut out = BTreeSet::new();
            for candidate in 0..n {
                let preds: BTreeSet<usize> = directed
                    .iter()
                    .filter(|(_, b)| *b == candidate)
                    .map(|(a, _)| *a)
                    .collect();
                if !preds.is_empty() && preds.iter().all(|p| frontier.contains(p)) {
                    out.insert(candidate);
                }
            }
            out
        }
    }
}

fn oracle_eval_path(
    steps: &[OracleStep],
    start: usize,
    n: usize,
    edges: &[(usize, usize)],
) -> BTreeSet<usize> {
    let mut frontier = BTreeSet::from([start]);
    for &step in steps {
        if frontier.is_empty() {
            break;
        }
        frontier = oracle_step(step, &frontier, n, edges);
    }
    frontier
}

fn oracle_eval_policy(
    allow: &[Vec<OracleStep>],
    deny: &[Vec<OracleStep>],
    start: usize,
    n: usize,
    edges: &[(usize, usize)],
) -> BTreeSet<usize> {
    let mut allowed = BTreeSet::new();
    for path in allow {
        allowed.extend(oracle_eval_path(path, start, n, edges));
    }
    let mut denied = BTreeSet::new();
    for path in deny {
        denied.extend(oracle_eval_path(path, start, n, edges));
    }
    allowed.difference(&denied).copied().collect()
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

pub(super) fn build_graph(
    execution: &ExecutionRequest<'_, '_>,
    n: usize,
    edges: &[(usize, usize)],
) -> (RelationalRuntime, Vec<EntityId>, SnapshotHandle) {
    let runtime = memory_runtime();
    let entities: Vec<EntityId> = (0..n)
        .map(|i| create_entity(execution, &runtime, &format!("v{i}")))
        .collect();
    if !edges.is_empty() {
        let mut tx = begin_main_transaction(&runtime);
        let mut batch = WorkerIntentBatch::new("oracle-edges");
        for (idx, &(from, to)) in edges.iter().enumerate() {
            batch = batch.push(MutationIntent::Create(CreateIntent::RelationAspects(
                RelationAspectCreateIntent {
                    partition_id: PartitionId::main(),
                    kind_id: RELATION_KIND,
                    client_key: ClientKey::raw(format!("e{idx}")),
                    source: EntityReference::Existing(entities[from]),
                    target: EntityReference::Existing(entities[to]),
                    aspect_patch: PortableRecordAspectPatch::new([]),
                },
            )));
        }
        tx.push_batch(batch, execution.allocation_policy()).unwrap();
        let commit = tx.commit(execution, &runtime).unwrap();
        release_test_commit_snapshot(&runtime, &commit);
    }
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    let snap = runtime
        .snapshots()
        .snapshot_for_observation(&basis.observation())
        .unwrap();
    (runtime, entities, snap)
}

fn to_plan(steps: &[OracleStep]) -> RelationalAuthorizationPathPlan {
    RelationalAuthorizationPathPlan::new(steps.iter().map(|s| s.to_traversal()), [])
}

#[test]
fn differential_oracle_matches_forward_and_subject_reach_across_random_cyclic_graphs() {
    let host_request = serial_request();
    let execution = &ExecutionRequest::serial(&host_request);
    let mut rng = SplitMix64(0x614_cafe_beef_0001);
    let n = 5_usize;

    let policies: Vec<(Vec<Vec<OracleStep>>, Vec<Vec<OracleStep>>)> = vec![
        (
            vec![vec![
                OracleStep::Transitive {
                    direction: Direction::Forward,
                    include_self: true,
                    max_depth: 2,
                },
                OracleStep::Single(Direction::Forward),
            ]],
            vec![vec![OracleStep::Single(Direction::Forward)]],
        ),
        (
            vec![vec![OracleStep::Transitive {
                direction: Direction::Forward,
                include_self: false,
                max_depth: 3,
            }]],
            vec![],
        ),
        (
            vec![vec![OracleStep::Transitive {
                direction: Direction::Reverse,
                include_self: false,
                max_depth: 3,
            }]],
            vec![],
        ),
        (
            vec![vec![
                OracleStep::Single(Direction::Forward),
                OracleStep::All(Direction::Forward),
            ]],
            vec![],
        ),
        (
            vec![vec![
                OracleStep::Transitive {
                    direction: Direction::Forward,
                    include_self: true,
                    max_depth: 2,
                },
                OracleStep::All(Direction::Forward),
            ]],
            vec![],
        ),
        (
            vec![
                vec![OracleStep::Single(Direction::Forward)],
                vec![OracleStep::Transitive {
                    direction: Direction::Forward,
                    include_self: false,
                    max_depth: 2,
                }],
            ],
            vec![
                vec![OracleStep::Single(Direction::Reverse)],
                vec![
                    OracleStep::Transitive {
                        direction: Direction::Forward,
                        include_self: false,
                        max_depth: 5,
                    },
                    OracleStep::All(Direction::Forward),
                ],
            ],
        ),
    ];

    for graph_idx in 0..30_usize {
        let mut edges = Vec::new();
        for a in 0..n {
            for b in 0..n {
                // ~28% edge density yields rich cycles, self-loops, and isolated nodes.
                if (rng.next() % 100) < 28 {
                    edges.push((a, b));
                }
            }
        }
        let (runtime, entities, snap) = build_graph(execution, n, &edges);
        for (policy_idx, (allow, deny)) in policies.iter().enumerate() {
            let allow_plans: Vec<_> = allow.iter().map(|p| to_plan(p)).collect();
            let deny_plans: Vec<_> = deny.iter().map(|p| to_plan(p)).collect();
            for u in 0..n {
                let expected: BTreeSet<EntityId> = oracle_eval_policy(allow, deny, u, n, &edges)
                    .into_iter()
                    .map(|idx| entities[idx])
                    .collect();
                let reach = runtime
                    .observe_subject_reach(
                        RelationalAuthorizationSubjectReachPlan::try_new(
                            snap.clone(),
                            entities[u],
                            ENTITY_KIND,
                            ENTITY_KIND,
                            allow_plans.clone(),
                            deny_plans.clone(),
                        )
                        .unwrap(),
                        execution,
                    )
                    .unwrap();
                assert_eq!(
                    reach.scopes(),
                    &expected,
                    "graph={graph_idx} policy={policy_idx} u={u} edges={edges:?}"
                );
                // Verify point-by-point `observe_authorization` on every target for first 10 graphs.
                if graph_idx < 10 {
                    let all_plans: Vec<_> =
                        allow_plans.iter().cloned().chain(
                            deny_plans.iter().cloned()
                                .map(RelationalAuthorizationPathPlan::requiring_complete_transitive),
                        ).collect();
                    for v in 0..n {
                        let obs = runtime
                            .observe_authorization(
                                RelationalAuthorizationObservationPlan::try_new(
                                    snap.clone(),
                                    entities[u],
                                    entities[v],
                                    ENTITY_KIND,
                                    ENTITY_KIND,
                                    all_plans.clone(),
                                )
                                .unwrap(),
                                execution,
                            )
                            .unwrap();
                        let allow_hit =
                            obs.paths()[..allow_plans.len()].iter().any(|p| p.matched());
                        let deny_hit = obs.paths()[allow_plans.len()..].iter().any(|p| p.matched());
                        assert_eq!(
                            allow_hit && !deny_hit,
                            expected.contains(&entities[v]),
                            "forward mismatch graph={graph_idx} policy={policy_idx} u={u} v={v}"
                        );
                    }
                }
            }
        }
        let _ = runtime.snapshots().release_snapshot(&snap);
    }
}
