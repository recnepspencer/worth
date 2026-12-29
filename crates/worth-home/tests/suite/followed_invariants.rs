//! Scoped invariants that read along relations: a rule over tasks that
//! follows `BLOCKED_BY` out to each task's blockers, and one that follows
//! `AFFECTS` in from the changes touching a task. The spine re-decides a
//! task when its own row changes, when a followed edge at it is added or
//! removed, and when a neighbour it reaches changes, over the graph before
//! and after the movement; rows and edges the rules do not follow decide
//! nothing. Each test records exactly which tasks each rule decided.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use worth_authz::FieldPolicy;
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, ConflictReason, EdgeDirection, Error, FollowHop, InvariantDecl, InvariantFollow,
    InvariantRefusal, InvariantScope, RelationDecl, Schema, ScopedRow, Tx, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{DeleteRule, GraphLaw, Value};

use super::fixture::unbounded_work;
use super::fixture::{clock, config, SCOPE};

pub(crate) const TASK: TableId = TableId::new(31);
pub(crate) const NOTE: TableId = TableId::new(32);
pub(crate) const CHANGE: TableId = TableId::new(33);
/// A task's `[done: Int]`, a note's `[text: Text]`, a change's `[open: Int]`.
pub(crate) const STATE: SchemaAspectId = SchemaAspectId::new(1);
pub(crate) const MEMO: SchemaAspectId = SchemaAspectId::new(2);
pub(crate) const OPEN: SchemaAspectId = SchemaAspectId::new(3);
/// Task -> task: the blockers a task waits on. Deleting a task detaches.
pub(crate) const BLOCKED_BY: u32 = 1;
/// Note -> task: a mention neither rule follows.
pub(crate) const MENTIONS: u32 = 2;
/// Change -> task: the changes touching a task.
pub(crate) const AFFECTS: u32 = 3;

pub(crate) const BLOCKERS: &str = "a done task's blockers are done";
pub(crate) const CHANGES: &str = "a done task has no open change";

/// Every `(rule, task)` a check decided, in order.
pub(crate) type Decided = Arc<Mutex<Vec<(&'static str, EntityId)>>>;

fn flag(row: &ScopedRow) -> bool {
    matches!(row.aspects[0].as_deref(), Some([Value::Int(1)]))
}

/// A rule over tasks following `relation` `direction`: a done task's
/// neighbours must all be `flag`ged (`want`).
fn rule(
    name: &'static str,
    (relation, direction, table, read): (u32, EdgeDirection, TableId, SchemaAspectId),
    want: bool,
    decided: &Decided,
) -> InvariantDecl {
    let seen = Arc::clone(decided);
    InvariantDecl::new(
        (name, TASK),
        &[STATE],
        |changed| Ok(InvariantScope::Row(changed.entity)),
        move |_, rows, _| {
            for row in rows {
                seen.lock().unwrap().push((name, row.entity));
                if flag(row) && row.neighbors[0].iter().any(|n| flag(n) != want) {
                    return Err(InvariantRefusal(format!("{name}: refused")));
                }
            }
            Ok(())
        },
    )
    .follows(InvariantFollow {
        hops: vec![FollowHop {
            relation,
            direction,
            table,
        }],
        reads: vec![read],
    })
}

pub(crate) fn schema(decided: &Decided) -> Schema {
    let open = FieldPolicy::Open;
    let out = (BLOCKED_BY, EdgeDirection::Out, TASK, STATE);
    let incoming = (AFFECTS, EdgeDirection::In, CHANGE, OPEN);
    Schema::builder()
        .table(TASK)
        .table(NOTE)
        .table(CHANGE)
        .aspect(AspectDecl::fields(STATE, TASK, &[open]))
        .aspect(AspectDecl::fields(MEMO, NOTE, &[open]))
        .aspect(AspectDecl::fields(OPEN, CHANGE, &[open]))
        .relation(
            RelationDecl::new(BLOCKED_BY, TASK, TASK)
                .laws(&[GraphLaw::OnDelete(DeleteRule::Detach)]),
        )
        .relation(RelationDecl::new(MENTIONS, NOTE, TASK))
        .relation(RelationDecl::new(AFFECTS, CHANGE, TASK))
        .invariant(rule(BLOCKERS, out, true, decided))
        .invariant(rule(CHANGES, incoming, false, decided))
        .build()
        .unwrap()
}

fn home() -> (Home, Decided) {
    let decided = Decided::default();
    let schema = schema(&decided);
    let (home, _) = Home::open(RamMedia::new(&RamDisk::new()), schema, config(&clock())).unwrap();
    (home, decided)
}

/// Creates a row of `table` whose one-field `aspect` holds `value`.
fn row(tx: &mut Tx, (table, aspect): (TableId, SchemaAspectId), value: Value) -> EntityId {
    let entity = tx.create(table, 0, SCOPE).unwrap();
    tx.put(entity, aspect, vec![value]).unwrap();
    entity
}

fn task(tx: &mut Tx, done: bool) -> EntityId {
    row(tx, (TASK, STATE), Value::Int(i64::from(done)))
}

fn set(tx: &mut Tx, entity: EntityId, aspect: SchemaAspectId, on: bool) -> Result<(), Error> {
    tx.put(entity, aspect, vec![Value::Int(i64::from(on))])
}

/// Commits `act`, whatever the rules decide.
fn setup<R>((home, _): &(Home, Decided), act: impl FnOnce(&mut Tx) -> Result<R, Error>) -> R {
    home.act(MAIN, act).unwrap().0
}

/// What the rules decide while `act` commits, and how it ended.
fn deciding<R>(
    (home, decided): &(Home, Decided),
    act: impl FnOnce(&mut Tx) -> Result<R, Error>,
) -> (Result<R, Error>, Vec<(&'static str, EntityId)>) {
    decided.lock().unwrap().clear();
    let outcome = home.act(MAIN, act).map(|(answer, _)| answer);
    (outcome, decided.lock().unwrap().clone())
}

fn refused_by<R: std::fmt::Debug>(outcome: Result<R, Error>, rule: &'static str) {
    match outcome {
        Err(Error::RuleViolated { rule: by, .. }) => assert_eq!(by, rule),
        other => panic!("expected `{rule}` to refuse, got {other:?}"),
    }
}

#[test]
fn an_added_or_removed_edge_redecides_the_task_it_hangs_from() {
    let world = home();
    let (a, b) = setup(&world, |tx| Ok((task(tx, false), task(tx, false))));
    let (landed, decided) = deciding(&world, |tx| tx.relate(BLOCKED_BY, a, b));
    landed.unwrap();
    assert_eq!(decided, vec![(BLOCKERS, a)], "the source, on add");
    let (landed, decided) = deciding(&world, |tx| tx.unrelate(BLOCKED_BY, a, b));
    landed.unwrap();
    assert_eq!(decided, vec![(BLOCKERS, a)], "the source, on remove");
    deciding(&world, |tx| set(tx, a, STATE, true)).0.unwrap();
    let (refused, _) = deciding(&world, |tx| tx.relate(BLOCKED_BY, a, b));
    refused_by(refused, BLOCKERS);
}

#[test]
fn a_changed_neighbour_redecides_every_task_reaching_it() {
    let world = home();
    let (a, b, c) = setup(&world, |tx| {
        let (a, b, c) = (task(tx, false), task(tx, true), task(tx, false));
        tx.relate(BLOCKED_BY, a, b)?;
        tx.relate(BLOCKED_BY, c, b)?;
        Ok((a, b, c))
    });
    let (landed, decided) = deciding(&world, |tx| set(tx, b, STATE, false));
    landed.unwrap();
    let blockers: BTreeSet<_> = (decided.iter())
        .filter(|(rule, _)| *rule == BLOCKERS)
        .map(|(_, task)| *task)
        .collect();
    assert_eq!(
        blockers,
        BTreeSet::from([a, b, c]),
        "the reopened task and both dependents"
    );
    setup(&world, |tx| {
        set(tx, b, STATE, true)?;
        set(tx, c, STATE, true)
    });
    let (refused, decided) = deciding(&world, |tx| set(tx, b, STATE, false));
    refused_by(refused, BLOCKERS);
    assert!(decided.contains(&(BLOCKERS, c)), "{decided:?}");
}

#[test]
fn rows_and_edges_no_rule_follows_decide_nothing() {
    let world = home();
    let (done, note, change) = setup(&world, |tx| {
        let note = row(tx, (NOTE, MEMO), Value::text("draft"));
        Ok((task(tx, true), note, row(tx, (CHANGE, OPEN), Value::Int(0))))
    });
    let (landed, decided) = deciding(&world, |tx| {
        tx.put(note, MEMO, vec![Value::text("final")])?;
        tx.relate(MENTIONS, note, done)?;
        set(tx, change, OPEN, true)?;
        row(tx, (NOTE, MEMO), Value::text("another"));
        Ok(())
    });
    landed.unwrap();
    assert_eq!(decided, vec![], "a mention, a note and a detached change");
}

#[test]
fn one_draft_may_reopen_a_blocker_it_also_detaches() {
    let world = home();
    let (a, b) = setup(&world, |tx| {
        let (a, b) = (task(tx, true), task(tx, true));
        tx.relate(BLOCKED_BY, a, b)?;
        Ok((a, b))
    });
    let (refused, _) = deciding(&world, |tx| set(tx, b, STATE, false));
    refused_by(refused, BLOCKERS);
    let (landed, decided) = deciding(&world, |tx| {
        set(tx, b, STATE, false)?;
        tx.unrelate(BLOCKED_BY, a, b)
    });
    landed.unwrap();
    assert!(decided.contains(&(BLOCKERS, a)), "{decided:?}");
    let (landed, decided) = deciding(&world, |tx| {
        tx.relate(BLOCKED_BY, a, b)?;
        tx.unrelate(BLOCKED_BY, a, b)
    });
    landed.unwrap();
    assert_eq!(decided, vec![], "an edge added and removed in one draft");
}

#[test]
fn an_incoming_follow_redecides_from_the_neighbour_side() {
    let world = home();
    let (t, x) = setup(&world, |tx| {
        let (t, x) = (task(tx, false), row(tx, (CHANGE, OPEN), Value::Int(1)));
        tx.relate(AFFECTS, x, t)?;
        Ok((t, x))
    });
    refused_by(deciding(&world, |tx| set(tx, t, STATE, true)).0, CHANGES);
    deciding(&world, |tx| {
        set(tx, x, OPEN, false)?;
        set(tx, t, STATE, true)
    })
    .0
    .unwrap();
    let (refused, decided) = deciding(&world, |tx| set(tx, x, OPEN, true));
    refused_by(refused, CHANGES);
    assert_eq!(decided, vec![(CHANGES, t)], "the task the change affects");
    let (refused, decided) = deciding(&world, |tx| {
        let y = row(tx, (CHANGE, OPEN), Value::Int(1));
        tx.relate(AFFECTS, y, t)
    });
    refused_by(refused, CHANGES);
    assert_eq!(decided, vec![(CHANGES, t)], "the target of the new edge");
}

#[test]
fn self_loops_cycles_and_deleted_neighbours_decide_once_without_looping() {
    let world = home();
    let (a, b) = setup(&world, |tx| {
        let (a, b) = (task(tx, true), task(tx, true));
        tx.relate(BLOCKED_BY, a, a)?;
        tx.relate(BLOCKED_BY, a, b)?;
        tx.relate(BLOCKED_BY, b, a)?;
        Ok((a, b))
    });
    let (refused, decided) = deciding(&world, |tx| set(tx, a, STATE, false));
    refused_by(refused, BLOCKERS);
    assert!(decided.contains(&(BLOCKERS, b)), "{decided:?}");
    let (landed, decided) = deciding(&world, |tx| tx.delete(b));
    landed.unwrap();
    assert_eq!(
        decided,
        vec![(BLOCKERS, a)],
        "the dependent the delete detached"
    );
    let (landed, decided) = deciding(&world, |tx| set(tx, a, STATE, false));
    landed.unwrap();
    assert_eq!(
        decided,
        vec![(BLOCKERS, a), (CHANGES, a)],
        "its self-loop only"
    );
}

#[test]
fn a_commit_relying_on_a_neighbourhood_moved_meanwhile_is_refused_to_run_again() {
    let world = home();
    let (a, b) = setup(&world, |tx| {
        let (a, b) = (task(tx, false), task(tx, true));
        tx.relate(BLOCKED_BY, a, b)?;
        Ok((a, b))
    });
    let mut reopen = world.0.begin(MAIN, None).unwrap();
    set(&mut reopen, b, STATE, false).unwrap();
    reopen.stage(&unbounded_work(), |_| Ok(())).unwrap();
    deciding(&world, |tx| set(tx, a, STATE, true)).0.unwrap();
    match world.0.commit(reopen) {
        worth_home::CommitOutcome::ProvenNoEffect(Error::Conflict(reason)) => {
            assert_eq!(reason, ConflictReason::ReadSetChanged);
        }
        other => panic!("expected the moved dependent to refuse the rebase, got {other:?}"),
    }
}

#[test]
fn a_commit_relying_on_an_edge_added_meanwhile_is_refused_to_run_again() {
    let world = home();
    let (a, b) = setup(&world, |tx| Ok((task(tx, true), task(tx, true))));
    let mut reopen = world.0.begin(MAIN, None).unwrap();
    set(&mut reopen, b, STATE, false).unwrap();
    deciding(&world, |tx| tx.relate(BLOCKED_BY, a, b))
        .0
        .unwrap();
    match world.0.commit(reopen) {
        worth_home::CommitOutcome::ProvenNoEffect(Error::Conflict(reason)) => {
            assert_eq!(reason, ConflictReason::ReadSetChanged);
        }
        other => panic!("expected the new dependent to refuse the rebase, got {other:?}"),
    }
}

#[test]
fn impact_names_followed_rules_without_probing_a_neighbor() {
    let (home, decided) = home();
    let reader = super::fixture::principal(1);
    super::fixture::admit(&home, reader, SCOPE, &[worth_authz::Ability::Read]);
    let (change, _) = home
        .act(MAIN, |tx| Ok(row(tx, (CHANGE, OPEN), Value::Int(1))))
        .unwrap();
    let budget = worth_relational::CausalBudget {
        max_depth: 1,
        max_nodes: 1,
    };
    let view = home.view(MAIN, reader, None).unwrap();
    assert_eq!(
        view.impact(change, OPEN, budget).unwrap().invariants,
        [CHANGES]
    );
    assert!(decided.lock().unwrap().is_empty());
}
