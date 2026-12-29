//! The commit-route Lean model's conformance vector, replayed against
//! production: after every commit, merge, pick, revert, rebased commit,
//! fast-forward, undo, redo, reopen and deletion, the branch stands at the
//! commit, and holds the derived outputs, that `RouteWriteSets.lean` records.

use std::collections::BTreeMap;

use worth_authz::FieldPolicy;
use worth_home::{CommitOutcome, DeleteNote, ForkNote, Home, MergeOptions, ReplayActor};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_relational::{
    AspectDecl, ConflictReason, DerivedDecl, DerivedOutput, DurabilityPolicy, Error, Schema, MAIN,
};
use worth_store::RamDisk;
use worth_value::Value;

use super::field_merge_vectors::lean_vector;
use super::fixture::{clock, open, NODE, SCOPE};

const ROUTES: &str =
    include_str!("../../../../proofs/lean/composition/relational_signal/RouteWriteSets.lean");

/// The model's inputs: `flag`, `x` and `y`.
const INPUTS: [SchemaAspectId; 3] = [
    SchemaAspectId::new(1),
    SchemaAspectId::new(2),
    SchemaAspectId::new(3),
];
/// Derived: `x` where `flag` is one, else `y`.
const CHOSEN: SchemaAspectId = SchemaAspectId::new(4);
/// Derived: ten times `CHOSEN`.
const SCALED: SchemaAspectId = SchemaAspectId::new(5);

fn number(fields: Option<&[Value]>) -> i64 {
    match fields {
        None => 0,
        Some([Value::Int(value)]) => *value,
        Some(other) => panic!("not one integer: {other:?}"),
    }
}

fn schema() -> Schema {
    let mut builder = Schema::builder().table(NODE);
    for aspect in INPUTS.into_iter().chain([CHOSEN, SCALED]) {
        builder = builder.aspect(AspectDecl::fields(aspect, NODE, &[FieldPolicy::Open]));
    }
    builder
        .derived(DerivedDecl::tracked(CHOSEN, |reads, node| {
            let [flag, x, y] = INPUTS;
            let side = if number(reads.get(node, flag)?.as_deref()) == 1 {
                x
            } else {
                y
            };
            let value = number(reads.get(node, side)?.as_deref());
            Ok(DerivedOutput::Inline(vec![Value::Int(value)]))
        }))
        .derived(DerivedDecl::tracked(SCALED, |reads, node| {
            let chosen = number(reads.get(node, CHOSEN)?.as_deref());
            Ok(DerivedOutput::Inline(vec![Value::Int(chosen * 10)]))
        }))
        .build()
        .expect("the schema is valid")
}

fn put(home: &Home, branch: BranchId, node: EntityId, input: u64, value: u64) {
    let input = INPUTS[usize::try_from(input).expect("an input")];
    let value = i64::try_from(value).expect("a small value");
    home.act(branch, |tx| tx.put(node, input, vec![Value::Int(value)]))
        .expect("the write commits");
}

fn held(home: &Home, branch: BranchId, node: EntityId) -> [i64; 2] {
    let mut tx = home.begin(branch, None).expect("begins");
    [CHOSEN, SCALED].map(|output| number(tx.get(node, output).expect("reads").as_deref()))
}

#[test]
fn every_commit_route_leaves_the_outputs_the_lean_model_records() {
    let vector = lean_vector(ROUTES, "routeVector");
    assert!(!vector.is_empty() && vector.len().is_multiple_of(7));
    let (disk, clock) = (RamDisk::new(), clock());
    let mut home = open(&disk, schema(), &clock);
    let node = home
        .act(MAIN, |tx| tx.create(NODE, 0, SCOPE))
        .expect("creates")
        .0;
    let mut branches = BTreeMap::from([(0, MAIN)]);
    let mut commits: BTreeMap<u64, CommitId> =
        BTreeMap::from([(0, home.branch(MAIN).expect("main").head())]);
    // A rebased commit opens when its branch first stands at its base.
    let mut opened = BTreeMap::new();
    for row in vector.chunks(7) {
        let &[route, at, a, b, head, chosen, scaled] = row else {
            unreachable!("rows are seven wide");
        };
        if route == 1 {
            let fork = home
                .fork(
                    branches[&a],
                    DurabilityPolicy::PowerLossDurable,
                    ForkNote::None,
                )
                .expect("forks");
            branches.insert(at, fork);
        }
        let branch = branches[&at];
        match route {
            0 => put(&home, branch, node, a, b),
            1 => {}
            2 | 6 => {
                let options = MergeOptions::default();
                home.merge_branch(branch, branches[&a], &options, None)
                    .expect("merges");
            }
            3 => drop(
                home.cherry_pick(branch, commits[&a], ReplayActor::System, None)
                    .expect("picks"),
            ),
            4 => drop(
                home.revert_commit(branch, commits[&a], ReplayActor::System, None)
                    .expect("reverts"),
            ),
            5 => {
                let outcome = home.commit(opened.remove(&a).expect("opened at its base"));
                let landed = !commits.contains_key(&head);
                assert_eq!(matches!(outcome, CommitOutcome::Committed(_)), landed);
                if !landed {
                    assert!(matches!(
                        outcome,
                        CommitOutcome::ProvenNoEffect(Error::Conflict(
                            ConflictReason::ReadSetChanged
                        ))
                    ));
                }
            }
            7 => drop(
                home.undo(&home.expected_head(branch).unwrap(), None)
                    .expect("undoes"),
            ),
            8 => drop(
                home.expected_head(branch)
                    .and_then(|head| home.redo(&head, &head, None))
                    .expect("redoes"),
            ),
            9 => {
                drop(home);
                home = open(&disk, schema(), &clock);
            }
            10 => {
                home.delete_branch(branch, None, DeleteNote::None)
                    .expect("deletes");
                assert!(home.branch(branch).is_err(), "row {row:?}");
                continue;
            }
            other => panic!("not a route: {other}"),
        }
        let now = home.branch(branch).expect("the branch").head();
        let fresh = !commits.values().any(|known| *known == now);
        assert_eq!(fresh, !commits.contains_key(&head), "row {row:?}");
        assert_eq!(*commits.entry(head).or_insert(now), now, "row {row:?}");
        assert_eq!(
            held(&home, branch, node).map(|output| u64::try_from(output).expect("an output")),
            [chosen, scaled],
            "row {row:?}"
        );
        for later in vector.chunks(7).filter(|later| later[0] == 5) {
            if fresh && later[1] == at && later[2] == head {
                let mut tx = home.begin(branch, None).expect("begins");
                let value = i64::try_from(later[3]).expect("a small value");
                tx.put(node, INPUTS[2], vec![Value::Int(value)])
                    .expect("writes");
                opened.insert(head, tx);
            }
        }
    }
    assert!(opened.is_empty(), "every rebased commit was landed");
}
