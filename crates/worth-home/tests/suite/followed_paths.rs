//! Scoped invariants that read along paths of relations: a rule over tasks
//! following `IN_MILESTONE` then `IN_PROJECT` to the project each task's
//! milestone belongs to, and one following `BLOCKED_BY` three hops. The
//! spine re-decides a task when an edge of the path at any hop it reaches
//! moves and when a row at the path's end changes, every hop it walked is
//! re-proved at the writer fence, a cycle is walked once per hop, and a
//! walk past its row budget refuses the commit, typed.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use worth_authz::FieldPolicy;
use worth_home::{CommitOutcome, ForkNote, Home, MergeOptions};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, ConflictReason, DurabilityPolicy, EdgeDirection, Error, FollowHop, InvariantDecl,
    InvariantFollow, InvariantRefusal, InvariantScope, RelationDecl, Schema, ScopedRow, Tx, MAIN,
    MAX_FOLLOW_NODES,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{clock, config, SCOPE};

const TASK: TableId = TableId::new(41);
const MILESTONE: TableId = TableId::new(42);
const PROJECT: TableId = TableId::new(43);
/// A task's `[active: Int]`, a milestone's `[due: Int]`, a project's
/// `[archived: Int]`.
const ACTIVE: SchemaAspectId = SchemaAspectId::new(21);
const DUE: SchemaAspectId = SchemaAspectId::new(22);
const ARCHIVED: SchemaAspectId = SchemaAspectId::new(23);
const IN_MILESTONE: u32 = 21;
const IN_PROJECT: u32 = 22;
const BLOCKED_BY: u32 = 23;

const LIVE: &str = "an active task's project is not archived";
const CHAIN: &str = "a task's blockers three hops away";

/// Every `(rule, task, rows reached)` a check decided, in order.
type Decided = Arc<Mutex<Vec<(&'static str, EntityId, Vec<EntityId>)>>>;

fn flag(row: &ScopedRow) -> bool {
    matches!(row.aspects[0].as_deref(), Some([Value::Int(1)]))
}

fn path(hops: &[(u32, TableId)], read: SchemaAspectId) -> InvariantFollow {
    let hops = (hops.iter())
        .map(|(relation, table)| FollowHop {
            relation: *relation,
            direction: EdgeDirection::Out,
            table: *table,
        })
        .collect();
    InvariantFollow {
        hops,
        reads: vec![read],
    }
}

/// A rule over tasks following `follow`, refusing an active task that
/// reaches a flagged row when `refuses`.
fn rule(
    name: &'static str,
    follow: InvariantFollow,
    refuses: bool,
    log: &Decided,
) -> InvariantDecl {
    let log = Arc::clone(log);
    let check = move |_: InvariantScope, rows: &[ScopedRow]| {
        for row in rows {
            let reached = row.neighbors[0].iter().map(|n| n.entity).collect();
            log.lock().unwrap().push((name, row.entity, reached));
            if refuses && flag(row) && row.neighbors[0].iter().any(flag) {
                return Err(InvariantRefusal(format!("{name}: refused")));
            }
        }
        Ok(())
    };
    let scope = |changed: worth_relational::ChangedRow| Ok(InvariantScope::Row(changed.entity));
    InvariantDecl::new((name, TASK), &[ACTIVE], scope, move |scope, rows, _| {
        check(scope, rows)
    })
    .follows(follow)
}

fn schema(log: &Decided) -> Schema {
    let open = [FieldPolicy::Open];
    let to_project = path(
        &[(IN_MILESTONE, MILESTONE), (IN_PROJECT, PROJECT)],
        ARCHIVED,
    );
    let blockers = path(&[(BLOCKED_BY, TASK); 3], ACTIVE);
    Schema::builder()
        .table(TASK)
        .table(MILESTONE)
        .table(PROJECT)
        .aspect(AspectDecl::fields(ACTIVE, TASK, &open))
        .aspect(AspectDecl::fields(DUE, MILESTONE, &open))
        .aspect(AspectDecl::fields(ARCHIVED, PROJECT, &open))
        .relation(RelationDecl::new(IN_MILESTONE, TASK, MILESTONE))
        .relation(RelationDecl::new(IN_PROJECT, MILESTONE, PROJECT))
        .relation(RelationDecl::new(BLOCKED_BY, TASK, TASK))
        .invariant(rule(LIVE, to_project, true, log))
        .invariant(rule(CHAIN, blockers, false, log))
        .build()
        .unwrap()
}

fn world() -> (Home, Decided) {
    let log = Decided::default();
    let schema = schema(&log);
    let (home, _) = Home::open(RamMedia::new(&RamDisk::new()), schema, config(&clock())).unwrap();
    (home, log)
}

fn row(tx: &mut Tx, (table, aspect): (TableId, SchemaAspectId), on: bool) -> EntityId {
    let entity = tx.create(table, 0, SCOPE).unwrap();
    set(tx, (entity, aspect), on).unwrap();
    entity
}

fn set(tx: &mut Tx, (entity, aspect): (EntityId, SchemaAspectId), on: bool) -> Result<(), Error> {
    tx.put(entity, aspect, vec![Value::Int(i64::from(on))])
}

/// A project `archived` or not, a milestone in it and an `active` task in
/// the milestone.
fn chain(
    tx: &mut Tx,
    active: bool,
    archived: bool,
) -> Result<(EntityId, EntityId, EntityId), Error> {
    let project = row(tx, (PROJECT, ARCHIVED), archived);
    let milestone = row(tx, (MILESTONE, DUE), false);
    let task = row(tx, (TASK, ACTIVE), active);
    tx.relate(IN_PROJECT, milestone, project)?;
    tx.relate(IN_MILESTONE, task, milestone)?;
    Ok((task, milestone, project))
}

fn setup<R>((home, _): &(Home, Decided), act: impl FnOnce(&mut Tx) -> Result<R, Error>) -> R {
    home.act(MAIN, act).unwrap().0
}

/// What `rule` decided while `act` commits, and how it ended.
fn deciding<R>(
    (home, log): &(Home, Decided),
    rule: &'static str,
    act: impl FnOnce(&mut Tx) -> Result<R, Error>,
) -> (Result<R, Error>, Vec<(EntityId, Vec<EntityId>)>) {
    log.lock().unwrap().clear();
    let outcome = home.act(MAIN, act).map(|(answer, _)| answer);
    let log = log.lock().unwrap();
    let decided = log.iter().filter(|(by, ..)| *by == rule);
    let decided = decided.map(|(_, task, reached)| (*task, reached.clone()));
    (outcome, decided.collect())
}

fn refused<R: std::fmt::Debug>(outcome: Result<R, Error>) {
    match outcome {
        Err(Error::RuleViolated { rule, .. }) => assert_eq!(rule, LIVE),
        other => panic!("expected `{LIVE}` to refuse, got {other:?}"),
    }
}

fn read_set_changed(outcome: CommitOutcome) {
    match outcome {
        CommitOutcome::ProvenNoEffect(Error::Conflict(reason)) => {
            assert_eq!(reason, ConflictReason::ReadSetChanged);
        }
        other => panic!("expected the moved path to refuse the rebase, got {other:?}"),
    }
}

#[test]
fn editing_a_row_two_hops_away_redecides_every_task_reaching_it() {
    let world = world();
    let (idle, busy, project, elsewhere) = setup(&world, |tx| {
        let (idle, milestone, project) = chain(tx, false, false)?;
        let busy = row(tx, (TASK, ACTIVE), true);
        tx.relate(IN_MILESTONE, busy, milestone)?;
        let (elsewhere, ..) = chain(tx, true, false)?;
        Ok((idle, busy, project, elsewhere))
    });
    let archive = |tx: &mut Tx| set(tx, (project, ARCHIVED), true);
    let (outcome, decided) = deciding(&world, LIVE, archive);
    refused(outcome);
    let reaching = BTreeSet::from([idle, busy]);
    assert!(decided.iter().any(|(task, _)| *task == busy), "{decided:?}");
    assert!(decided
        .iter()
        .all(|(t, reached)| reaching.contains(t) && reached == &[project]));
    setup(&world, |tx| set(tx, (busy, ACTIVE), false));
    let (outcome, decided) = deciding(&world, LIVE, archive);
    outcome.unwrap();
    let tasks: BTreeSet<EntityId> = decided.iter().map(|(task, _)| *task).collect();
    assert_eq!(tasks, reaching, "both tasks reaching it, not {elsewhere:?}");
    refused(deciding(&world, LIVE, |tx| set(tx, (idle, ACTIVE), true)).0);
}

#[test]
fn an_edge_moved_at_the_second_hop_redecides_the_tasks_behind_it() {
    let world = world();
    let (task, milestone, project, closed) = setup(&world, |tx| {
        let (task, milestone, project) = chain(tx, true, false)?;
        Ok((task, milestone, project, row(tx, (PROJECT, ARCHIVED), true)))
    });
    let (outcome, decided) = deciding(&world, LIVE, |tx| {
        tx.unrelate(IN_PROJECT, milestone, project)?;
        tx.relate(IN_PROJECT, milestone, closed)
    });
    refused(outcome);
    assert_eq!(
        decided,
        vec![(task, vec![closed])],
        "the task behind the edge"
    );
    let (outcome, decided) = deciding(&world, LIVE, |tx| {
        let empty = row(tx, (MILESTONE, DUE), false);
        tx.relate(IN_PROJECT, empty, closed)
    });
    outcome.unwrap();
    assert_eq!(decided, vec![], "a milestone no task is in");
}

#[test]
fn a_commit_relying_on_a_second_hop_moved_meanwhile_is_refused_to_run_again() {
    for relink in [false, true] {
        let world = world();
        let (task, milestone, project, closed) = setup(&world, |tx| {
            let (task, milestone, project) = chain(tx, false, false)?;
            Ok((task, milestone, project, row(tx, (PROJECT, ARCHIVED), true)))
        });
        let mut activate = world.0.begin(MAIN, None).unwrap();
        set(&mut activate, (task, ACTIVE), true).unwrap();
        activate.stage(&unbounded_work(), |_| Ok(())).unwrap();
        // Lawful on the head it lands on, where the task is idle.
        setup(&world, |tx| match relink {
            false => set(tx, (project, ARCHIVED), true),
            true => {
                tx.unrelate(IN_PROJECT, milestone, project)?;
                tx.relate(IN_PROJECT, milestone, closed)
            }
        });
        read_set_changed(world.0.commit(activate));
    }
}

#[test]
fn a_three_task_cycle_is_walked_once_per_hop_and_ends() {
    let world = world();
    let (a, b, c) = setup(&world, |tx| {
        let (a, b, c) = (
            row(tx, (TASK, ACTIVE), false),
            row(tx, (TASK, ACTIVE), false),
            row(tx, (TASK, ACTIVE), false),
        );
        for (from, to) in [(a, b), (b, c), (c, a)] {
            tx.relate(BLOCKED_BY, from, to)?;
        }
        Ok((a, b, c))
    });
    let (outcome, decided) = deciding(&world, CHAIN, |tx| set(tx, (a, ACTIVE), true));
    outcome.unwrap();
    assert_eq!(decided, vec![(a, vec![a])], "three hops round the cycle");
    let (outcome, decided) = deciding(&world, CHAIN, |tx| tx.relate(BLOCKED_BY, a, c));
    outcome.unwrap();
    // The new edge stands at every hop: a hangs it from hop one, c from
    // hop two and b from hop three. a reaches {b, c}, then {a, c}, then
    // {a, b, c}: each level a set, a cycle re-entering it a level on.
    let subjects: BTreeSet<EntityId> = decided.iter().map(|(task, _)| *task).collect();
    assert_eq!(subjects, BTreeSet::from([a, b, c]), "{decided:?}");
    let from_a = decided.iter().find(|(task, _)| *task == a).map(|(_, r)| r);
    let mut all = vec![a, b, c];
    all.sort();
    assert_eq!(from_a, Some(&all));
}

#[test]
fn a_path_entering_more_rows_than_its_budget_is_refused_typed() {
    let world = world();
    let hub = setup(&world, |tx| {
        let hub = row(tx, (TASK, ACTIVE), false);
        // The hub and its blockers fill the budget exactly.
        for _ in 1..MAX_FOLLOW_NODES {
            let blocker = row(tx, (TASK, ACTIVE), false);
            tx.relate(BLOCKED_BY, hub, blocker)?;
        }
        Ok(hub)
    });
    let outcome = world.0.act(MAIN, |tx| {
        let one_more = row(tx, (TASK, ACTIVE), false);
        tx.relate(BLOCKED_BY, hub, one_more)
    });
    match outcome {
        Err(error @ Error::FollowBudget { .. }) => {
            assert_eq!(error.spec().code, "REL_FOLLOW_BUDGET");
            let Error::FollowBudget { rule, limit } = error else {
                unreachable!()
            };
            assert_eq!((rule, limit), (CHAIN, MAX_FOLLOW_NODES));
        }
        other => panic!("expected the follow budget to refuse, got {other:?}"),
    }
}

#[test]
fn a_merge_joining_a_link_and_an_archive_made_apart_is_refused() {
    let world = world();
    let (task, milestone, project) = setup(&world, |tx| {
        let task = row(tx, (TASK, ACTIVE), true);
        let (_, milestone, project) = chain(tx, false, false)?;
        Ok((task, milestone, project))
    });
    let home = &world.0;
    let linked = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(linked, |tx| tx.relate(IN_MILESTONE, task, milestone))
        .unwrap();
    setup(&world, |tx| set(tx, (project, ARCHIVED), true));
    let options = MergeOptions::default();
    for (target, source) in [(MAIN, linked), (linked, MAIN)] {
        refused(home.merge_branch(target, source, &options, None));
    }
}

#[test]
fn table_paths_match_independent_row_walks_through_a_diamond_and_cycle() {
    let log = Decided::default();
    let hops = path(&[(BLOCKED_BY, TASK); 3], ACTIVE);
    let recorded = log.clone();
    let table = InvariantDecl::new(
        ("all", TASK),
        &[ACTIVE],
        |_| Ok(InvariantScope::Table),
        move |_, rows, _| {
            for row in rows {
                let reached = row.neighbors[0].iter().map(|r| r.entity).collect();
                recorded.lock().unwrap().push(("all", row.entity, reached));
            }
            Ok(())
        },
    )
    .follows(hops.clone());
    let schema = Schema::builder()
        .table(TASK)
        .aspect(AspectDecl::fields(ACTIVE, TASK, &[FieldPolicy::Open]))
        .relation(RelationDecl::new(BLOCKED_BY, TASK, TASK))
        .invariant(rule(CHAIN, hops, false, &log))
        .invariant(table)
        .build()
        .unwrap();
    let (home, _) = Home::open(RamMedia::new(&RamDisk::new()), schema, config(&clock())).unwrap();
    let ((a, b), _) = home
        .act(MAIN, |tx| {
            let mut make = || row(tx, (TASK, ACTIVE), false);
            let (a, b, c, d, e) = (make(), make(), make(), make(), make());
            for (from, to) in [(a, c), (a, d), (b, c), (b, d), (c, e), (d, e), (e, a)] {
                tx.relate(BLOCKED_BY, from, to)?;
            }
            Ok((a, b))
        })
        .unwrap();
    let log = log.lock().unwrap();
    let results = |name| {
        log.iter()
            .filter(|(rule, ..)| *rule == name)
            .map(|(_, row, reached)| (*row, reached.clone()))
            .collect::<Vec<_>>()
    };
    let table = results("all");
    assert_eq!(table, results(CHAIN));
    assert_eq!(table.len(), 5);
    for start in [a, b] {
        assert!(table.contains(&(start, vec![a])));
    }
}
