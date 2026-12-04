//! A fully materialized authorization path (#777, opt-in): the closure of the
//! path's product graph, kept in the edges' own commit with the same
//! delete-and-rederive kernel, refused past its declared pairs, versioned
//! with every root, and read by authorization as one pair (a point check) or
//! one range (a listing).
//!
//! The path is `p -R-> x -R*-> y -R-> s`. Every materialized decision is
//! checked against the same path walked live at the same snapshot, and must
//! have read the materialization's pair.
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationCounters as Counters, RelationalAuthorizationObservationPlan,
    RelationalAuthorizationPathPlan, RelationalAuthorizationReachabilityDependency as Read,
    RelationalAuthorizationSubjectReachPlan, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection as Direction,
    RelationalAuthorizationTraversalMode as Mode,
};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::{
    AuthorizationPathMaterializationDefinition, DerivedIndexDefinition, DerivedIndexId,
    DerivedIndexKind, MaterializedPathStep, MaterializedStepDirection, MaterializedStepMode,
    ReachabilityOverBudget,
};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::super::point_check::{
    current_snapshot, delete_relation, entities, relation, ENTITY_KIND, RELATION_KIND,
};
use super::install_closure;

#[derive(Clone, Copy)]
pub(super) struct Indexes {
    pub(super) closure: DerivedIndexId,
    pub(super) path: DerivedIndexId,
}

pub(super) fn install(runtime: &RelationalRuntime, max_pairs: u64) -> Indexes {
    let closure = install_closure(runtime, 64, 1 << 20);
    let step = |mode| MaterializedPathStep {
        relation_kind: RELATION_KIND,
        direction: MaterializedStepDirection::Forward,
        from_kind: ENTITY_KIND,
        to_kind: ENTITY_KIND,
        mode,
    };
    let path = runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "certification-path".into(),
            kind: DerivedIndexKind::AuthorizationPathMaterialization(
                AuthorizationPathMaterializationDefinition {
                    principal_kind: ENTITY_KIND,
                    steps: vec![
                        step(MaterializedStepMode::Single),
                        step(MaterializedStepMode::Closure { include_self: true }),
                        step(MaterializedStepMode::Single),
                    ],
                    max_pairs,
                },
            ),
            branch_scoped: true,
            unique_entity_kind: None,
        })
        .expect("the materialization installs")
        .index_id;
    Indexes { closure, path }
}

/// `R ; R*(64) ; R`, read from the materialization when `indexes` is given.
pub(super) fn path(indexes: Option<Indexes>) -> RelationalAuthorizationPathPlan {
    let step = |mode| {
        RelationalAuthorizationTraversal::with_mode(
            RELATION_KIND,
            ENTITY_KIND,
            ENTITY_KIND,
            Direction::Forward,
            mode,
        )
    };
    let middle = step(Mode::Transitive {
        include_self: true,
        max_depth: 64,
    });
    let middle = match indexes {
        Some(indexes) => middle.reading_reachability_index(indexes.closure),
        None => middle,
    };
    let path =
        RelationalAuthorizationPathPlan::new([step(Mode::Single), middle, step(Mode::Single)], []);
    match indexes {
        Some(indexes) => path.reading_materialization(indexes.path),
        None => path,
    }
}

pub(super) struct Judged {
    pub(super) witness: Option<Vec<EntityId>>,
    pub(super) counters: Counters,
}

pub(super) fn judge(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    (principal, scope): (EntityId, EntityId),
    indexes: Option<Indexes>,
) -> Judged {
    let plan = RelationalAuthorizationObservationPlan::try_new(
        snapshot.clone(),
        principal,
        scope,
        ENTITY_KIND,
        ENTITY_KIND,
        [path(indexes)],
    )
    .expect("a valid path");
    let evidence = runtime
        .observe_authorization(plan, execution)
        .expect("observable");
    if let Some(indexes) = indexes {
        let probe = Read::Pair {
            index: indexes.path,
            from: principal,
            to: scope,
        };
        assert!(
            evidence.paths()[0].reachability_reads().contains(&probe),
            "the decision on {:?} did not read the materialization",
            (principal, scope)
        );
    }
    Judged {
        witness: evidence.paths()[0]
            .witness()
            .map(|witness| witness.entities().to_vec()),
        counters: evidence.counters(),
    }
}

/// The materialized decision (and least witness), after checking both
/// against the live walk at `snapshot`.
pub(super) fn allows_at(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    pair: (EntityId, EntityId),
    indexes: Indexes,
) -> bool {
    let materialized = judge(execution, runtime, snapshot, pair, Some(indexes));
    let live = judge(execution, runtime, snapshot, pair, None);
    assert_eq!(
        materialized.witness, live.witness,
        "materialization and live walk disagree on {pair:?}"
    );
    materialized.witness.is_some()
}

pub(super) fn allows(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    pair: (EntityId, EntityId),
    indexes: Indexes,
) -> bool {
    let snapshot = current_snapshot(runtime);
    let allowed = allows_at(execution, runtime, &snapshot, pair, indexes);
    runtime
        .snapshots()
        .release_snapshot(&snapshot)
        .expect("release");
    allowed
}

/// Every scope the principal reaches, materialized and live.
fn listed(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    principal: EntityId,
    indexes: Indexes,
) -> (Vec<EntityId>, Counters) {
    let snapshot = current_snapshot(runtime);
    let reach = |indexes| {
        runtime
            .observe_subject_reach(
                RelationalAuthorizationSubjectReachPlan::try_new(
                    snapshot.clone(),
                    principal,
                    ENTITY_KIND,
                    ENTITY_KIND,
                    [path(indexes)],
                    [],
                )
                .expect("a valid allow path"),
                execution,
            )
            .expect("subject reach is observable")
    };
    let materialized = reach(Some(indexes));
    let live = reach(None);
    assert_eq!(materialized.scopes(), live.scopes());
    runtime
        .snapshots()
        .release_snapshot(&snapshot)
        .expect("release");
    (
        materialized.scopes().iter().copied().collect(),
        materialized.counters(),
    )
}

#[test]
fn deletion_keeps_alternative_paths_and_drops_what_a_cut_cycle_supported() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let indexes = install(&runtime, 1 << 16);
    let [p, x, a, b, y, s] = entities(execution, &runtime, "m", 6)[..] else {
        unreachable!("six entities")
    };
    // p -> x, a diamond x -> {a, b} -> y, and y -> s.
    relation(execution, &runtime, "px", p, x);
    let xa = relation(execution, &runtime, "xa", x, a);
    relation(execution, &runtime, "xb", x, b);
    relation(execution, &runtime, "ay", a, y);
    let by = relation(execution, &runtime, "by", b, y);
    relation(execution, &runtime, "ys", y, s);
    assert!(allows(execution, &runtime, (p, s), indexes));
    delete_relation(execution, &runtime, xa);
    assert!(
        allows(execution, &runtime, (p, s), indexes),
        "x -> b -> y remains"
    );
    // A cycle a -> y -> a, entered only through b -> y: cutting b -> y drops
    // every pair the cycle supported.
    relation(execution, &runtime, "ya", y, a);
    assert!(
        allows(execution, &runtime, (p, a), indexes),
        "x -> b -> y -> a"
    );
    let (scopes, _) = listed(execution, &runtime, p, indexes);
    assert!(scopes.contains(&a) && scopes.contains(&s));
    delete_relation(execution, &runtime, by);
    for pair in [(p, s), (p, a), (p, y), (x, s)] {
        assert!(
            !allows(execution, &runtime, pair, indexes),
            "{pair:?} lost its last path"
        );
    }
    let (scopes, counters) = listed(execution, &runtime, p, indexes);
    assert!(!scopes.contains(&s));
    assert_eq!(
        counters.reachability_ranges_read, 1,
        "a listing reads one range"
    );
}

#[test]
fn deleting_an_entity_removes_every_path_through_it() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let indexes = install(&runtime, 1 << 16);
    let [p, x, m, y, s] = entities(execution, &runtime, "e", 5)[..] else {
        unreachable!("five entities")
    };
    for (key, from, to) in [("px", p, x), ("xm", x, m), ("my", m, y), ("ys", y, s)] {
        relation(execution, &runtime, key, from, to);
    }
    assert!(allows(execution, &runtime, (p, s), indexes));
    let commit = worth_testkit_relational::ordinary_records::delete_entity(execution, &runtime, m);
    worth_testkit_relational::aspect_storage::publications::release_test_commit_snapshot(
        &runtime, &commit,
    );
    assert!(!allows(execution, &runtime, (p, s), indexes));
    assert!(!allows(execution, &runtime, (p, y), indexes));
}

/// A commit past the declared pairs commits: the materialization goes over
/// budget, its paths are evaluated without it (same decisions, counted as
/// fallbacks, its pair unread), and cutting the extra link restores it.
#[test]
fn a_commit_past_the_declared_pairs_falls_back_and_returns_when_cut() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let indexes = install(&runtime, 48);
    let state = || {
        let snapshot = current_snapshot(&runtime);
        let states = runtime
            .reachability_index_states(&snapshot, [indexes.path], execution)
            .expect("installed");
        runtime
            .snapshots()
            .release_snapshot(&snapshot)
            .expect("release");
        states[0].over_budget
    };
    let nodes = entities(execution, &runtime, "cap", 7);
    let mut over = None;
    for hop in 0..6 {
        let link = relation(
            execution,
            &runtime,
            &format!("l{hop}"),
            nodes[hop],
            nodes[hop + 1],
        );
        if state().is_some() {
            over = Some((hop, link));
            break;
        }
    }
    let (hop, link) = over.expect("a growing chain passes 48 product pairs");
    assert!(hop >= 2, "the first links fit");
    assert_eq!(
        state(),
        Some(ReachabilityOverBudget::Pairs { maximum_pairs: 48 })
    );
    let pair = (nodes[0], nodes[hop + 1]);
    let snapshot = current_snapshot(&runtime);
    let plan = RelationalAuthorizationObservationPlan::try_new(
        snapshot.clone(),
        pair.0,
        pair.1,
        ENTITY_KIND,
        ENTITY_KIND,
        [path(Some(indexes))],
    )
    .expect("a valid path");
    let evidence = runtime
        .observe_authorization(plan, execution)
        .expect("observable");
    let live = judge(execution, &runtime, &snapshot, pair, None);
    assert_eq!(
        evidence.paths()[0]
            .witness()
            .map(|witness| witness.entities().to_vec()),
        live.witness,
        "the fallback decides as the live walk does"
    );
    assert!(live.witness.is_some());
    assert!(evidence.counters().reachability_fallbacks >= 1);
    assert!(
        !evidence.paths()[0]
            .reachability_reads()
            .iter()
            .any(|read| matches!(
                read,
                Read::Pair { index, .. } | Read::Range { index, .. } if *index == indexes.path
            )),
        "an over-budget materialization is not read"
    );
    runtime
        .snapshots()
        .release_snapshot(&snapshot)
        .expect("release");
    delete_relation(execution, &runtime, link);
    assert_eq!(state(), None, "back within the declaration");
    assert!(allows(execution, &runtime, (nodes[0], nodes[hop]), indexes));
}
