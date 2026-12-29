//! A gate may judge the movement itself: who moves the ref, how — a
//! revert told apart from a commit — and how each row it reads stood
//! before. Over the changed-rows scope it reads only the rows the movement
//! changed, deletions included, never one it left alone, so a concurrent
//! edit of another row leaves its commit to land where a whole-table
//! gate's is run again. A program transition moves the ref as the
//! principal it was authorized for, who may bypass a gate it holds the
//! bypass of at the instant the transition commits.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use worth_authz::{Ability, Bypass, Grant, GrantTarget, Rights};
use worth_home::{CommitOutcome, Home, ReplayActor};
use worth_id::{EntityId, TableId};
use worth_relational::{
    BranchPolicyDecl, ConflictReason, Error, GateDecl, GateLanding, InvariantScope, RefMove,
    RowBefore, ScopedRow, MAIN,
};
use worth_store::RamDisk;
use worth_value::{Timestamp, Value};

use super::fixture::unbounded_work;
use super::fixture::{clock, open, principal, NODE, SCOPE};
use super::governed::{
    builder, govern, grant, home, item, newest, schema, ALICE, NAME, NO_BAD, OVERRIDE, POLICY,
};

/// Every movement the gate decided: how and by whom it moved, and each
/// row it was handed as `(row, name before, name after)`; a deleted row
/// has no name after.
type Seen = Arc<Mutex<Vec<(GateLanding, Vec<Decided>)>>>;
type Decided = (EntityId, Option<RowBefore>, Option<Vec<Value>>);

/// A gate over `scope` recording what it reads; it refuses nothing.
fn recording(scope: InvariantScope, seen: &Seen) -> GateDecl {
    let seen = Arc::clone(seen);
    let check = move |landing: &GateLanding,
                      _: InvariantScope,
                      rows: &[ScopedRow],
                      _: worth_relational::CheckReads<'_>| {
        let decided = (rows.iter())
            .map(|row| {
                let after = row.aspects.first().cloned().flatten();
                assert_eq!(after.is_none(), row.deleted, "{row:?}");
                (row.entity, row.before.clone(), after)
            })
            .collect();
        seen.lock().unwrap().push((landing.clone(), decided));
        Ok(())
    };
    GateDecl::new((NO_BAD, NODE), &[NAME], move |_| Ok(scope), check)
}

/// A governed home whose gate records over `scope`, with twenty items
/// and Alice writing them.
fn world(scope: InvariantScope) -> (Home, Seen, Vec<EntityId>) {
    let seen = Seen::default();
    let home = home(schema(
        BranchPolicyDecl::new(POLICY).gate(recording(scope, &seen)),
        None,
    ));
    let writer = [
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ];
    grant(&home, ALICE, &writer, GrantTarget::Branch(MAIN));
    grant(&home, ALICE, &writer, GrantTarget::Scope(SCOPE));
    let items = (home.act(MAIN, |tx| {
        (0..20).map(|i| item(tx, &format!("item {i}"), 1)).collect()
    }))
    .unwrap()
    .0;
    govern(&home, MAIN);
    seen.lock().unwrap().clear();
    (home, seen, items)
}

fn rename(home: &Home, item: EntityId, name: &str) -> Result<(), Error> {
    let mut tx = home.begin(MAIN, Some(principal(ALICE).into()))?;
    tx.put(item, NAME, vec![Value::text(name)])?;
    home.commit(tx).into_result().map(drop)
}

fn text(name: &str) -> Option<Vec<Value>> {
    Some(vec![Value::text(name)])
}

#[test]
fn a_changed_rows_gate_reads_only_what_a_commit_changed_with_how_it_stood() {
    let (home, seen, items) = world(InvariantScope::Changed);
    rename(&home, items[3], "renamed").unwrap();
    let stood = RowBefore::Stood {
        scope: SCOPE,
        aspects: vec![text("item 3")],
    };
    let decided = seen.lock().unwrap().clone();
    assert_eq!(decided.len(), 1, "{decided:?}");
    assert_eq!(decided[0].1, vec![(items[3], Some(stood), text("renamed"))]);
    seen.lock().unwrap().clear();
    let mut tx = home.begin(MAIN, Some(principal(ALICE).into())).unwrap();
    let fresh = item(&mut tx, "fresh", 1).unwrap();
    home.commit(tx).into_result().unwrap();
    let decided = seen.lock().unwrap().clone();
    let created = (fresh, Some(RowBefore::Absent), text("fresh"));
    assert_eq!(decided[0].1, vec![created], "a created row stood nowhere");
}

#[test]
fn a_whole_table_gate_reads_every_row_each_as_it_stood() {
    let (home, seen, items) = world(InvariantScope::Table);
    rename(&home, items[3], "renamed").unwrap();
    let decided = seen.lock().unwrap().clone();
    let rows = &decided[0].1;
    assert_eq!(rows.len(), items.len());
    let unchanged = rows.iter().filter(|r| r.1 == Some(RowBefore::Unchanged));
    assert_eq!(
        unchanged.count(),
        items.len() - 1,
        "only the renamed row moved"
    );
}

#[test]
fn an_expired_gate_allows_break_glass_to_obtain_its_bounded_bypass() {
    use super::emergency_elevation::{request, RESPONDER, TTL};
    use super::governed::act_as;

    let time = clock();
    let gate = GateDecl::new(
        (NO_BAD, NODE),
        &[NAME],
        |_| Ok(InvariantScope::Table),
        |landing, _, _, _| {
            if landing.now >= Timestamp::from_unix_micros(2_000_000) {
                return Err(worth_relational::GateRefusal::default());
            }
            Ok(())
        },
    )
    .bypassable_by(Bypass::By(OVERRIDE));
    let schema = schema(BranchPolicyDecl::new(POLICY).gate(gate), None);
    let home = open(&RamDisk::new(), schema, &time);
    let target = GrantTarget::Branch(MAIN);
    let rights = [Ability::Enter, Ability::Commit, Ability::BreakGlass];
    grant(&home, RESPONDER, &rights, target);
    grant(
        &home,
        RESPONDER,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    govern(&home, MAIN);
    let write = || {
        act_as(&home, (MAIN, RESPONDER), |tx| {
            item(tx, "repair", 1).map(drop)
        })
    };
    write().unwrap();
    time.advance(Duration::from_secs(1)).unwrap();
    let before = home.branch(MAIN).unwrap().head();
    assert!(matches!(
        write(),
        Err(Error::GateRefused { gate: NO_BAD, .. })
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), before);

    let mut elevation = request(TTL);
    elevation.target = target;
    elevation.rights = Rights::of(&[Ability::Custom(OVERRIDE)]);
    let audit = home.activate_break_glass(&elevation).unwrap();
    assert_eq!(
        audit.receipt.commit(),
        Some(home.branch(MAIN).unwrap().head())
    );
    assert_ne!(home.branch(MAIN).unwrap().head(), before);
    write().unwrap();
    assert_eq!(newest(&home, MAIN).bypassed, vec![NO_BAD]);
    time.advance(TTL).unwrap();
    assert!(matches!(
        write(),
        Err(Error::GateRefused { gate: NO_BAD, .. })
    ));
}

/// Alice renames one item while another commit renames another; whether
/// her commit still lands.
fn concurrent_rename_lands(scope: InvariantScope) -> Result<(), ConflictReason> {
    let (home, _, items) = world(scope);
    let mut tx = home.begin(MAIN, Some(principal(ALICE).into())).unwrap();
    tx.put(items[0], NAME, vec![Value::text("mine")]).unwrap();
    tx.stage(&unbounded_work(), |_| Ok(())).unwrap();
    rename(&home, items[1], "theirs").unwrap();
    match home.commit(tx) {
        CommitOutcome::ProvenNoEffect(Error::Conflict(reason)) => Err(reason),
        other => other.into_result().map(drop).map_err(|e| panic!("{e:?}")),
    }
}

#[test]
fn a_changed_rows_gate_never_reads_a_row_another_commit_moves_meanwhile() {
    concurrent_rename_lands(InvariantScope::Changed).unwrap();
    assert_eq!(
        concurrent_rename_lands(InvariantScope::Table),
        Err(ConflictReason::ReadSetChanged),
        "the whole-table twin read the other row"
    );
}

#[test]
fn a_gate_learns_who_moves_the_ref_and_tells_a_revert_from_a_commit_and_an_undo() {
    let (home, seen, items) = world(InvariantScope::Changed);
    let mut tx = home.begin(MAIN, Some(principal(ALICE).into())).unwrap();
    tx.put(items[0], NAME, vec![Value::text("renamed")])
        .unwrap();
    let commit = home.commit(tx).into_result().unwrap().commit().unwrap();
    home.revert_commit(MAIN, commit, ReplayActor::System, None)
        .unwrap();
    home.undo(&home.expected_head(MAIN).unwrap(), Some(principal(ALICE)))
        .unwrap();
    let moves: Vec<_> = (seen.lock().unwrap().iter())
        .inspect(|(landing, _)| assert!(landing.edits.is_empty(), "{landing:?}"))
        .map(|(landing, _)| (landing.movement, landing.actor))
        .collect();
    let alice = Some(principal(ALICE));
    assert_eq!(
        moves,
        vec![
            (RefMove::Commit, alice),
            (RefMove::Revert, None),
            (RefMove::Rewind, alice)
        ]
    );
}

#[test]
fn a_changed_rows_gate_reads_a_deleted_row_as_it_stood() {
    let (home, seen, items) = world(InvariantScope::Changed);
    let mut tx = home.begin(MAIN, Some(principal(ALICE).into())).unwrap();
    tx.delete(items[4]).unwrap();
    home.commit(tx).into_result().unwrap();
    let stood = RowBefore::Stood {
        scope: SCOPE,
        aspects: vec![text("item 4")],
    };
    let decided = seen.lock().unwrap().clone();
    assert_eq!(decided[0].1, vec![(items[4], Some(stood), None)]);
}

/// A gate recording who moved the ref, refusing every movement unless
/// its bypass holder makes it.
fn refusing(seen: &Seen) -> GateDecl {
    let seen = Arc::clone(seen);
    let check = move |landing: &GateLanding,
                      _: InvariantScope,
                      _: &[ScopedRow],
                      _: worth_relational::CheckReads<'_>| {
        seen.lock().unwrap().push((landing.clone(), Vec::new()));
        Err(worth_relational::GateRefusal::default())
    };
    GateDecl::new(
        (NO_BAD, NODE),
        &[NAME],
        |_| Ok(InvariantScope::Changed),
        check,
    )
    .bypassable_by(Bypass::By(OVERRIDE))
}

#[test]
fn a_program_transition_moves_the_ref_as_its_authorized_principal() {
    let seen = Seen::default();
    let policy = BranchPolicyDecl::new(POLICY).gate(refusing(&seen));
    let migrating = builder(policy, None, &[]).program_transitions(Ability::Approve);
    let home = home(migrating.policy(super::governed::rebac()).build().unwrap());
    let item = home.act(MAIN, |tx| item(tx, "item", 1)).unwrap().0;
    govern(&home, MAIN);
    let rights = [Ability::Approve, Ability::Custom(OVERRIDE)];
    grant(&home, ALICE, &rights, GrantTarget::Branch(MAIN));
    let rename = |tx: &mut worth_relational::Tx| tx.put(item, NAME, vec![Value::text("moved")]);
    home.with_program_transition(principal(ALICE), MAIN, rename)
        .unwrap();
    let landed = seen.lock().unwrap().clone();
    assert_eq!(landed[0].0.actor, Some(principal(ALICE)));
    assert_eq!(newest(&home, MAIN).bypassed, vec![NO_BAD]);
}

/// Runs a program transition for Alice, whose bypass of the refusing gate
/// lapses one second in, the clock passing that instant mid-migration
/// when `lapsing`.
fn transition_bypassing(lapsing: bool) -> Result<(), Error> {
    let policy = BranchPolicyDecl::new(POLICY).gate(refusing(&Seen::default()));
    let migrating = builder(policy, None, &[]).program_transitions(Ability::Approve);
    let clock = clock();
    let schema = migrating.policy(super::governed::rebac()).build().unwrap();
    let home = open(&RamDisk::new(), schema, &clock);
    let item = home.act(MAIN, |tx| item(tx, "item", 1)).unwrap().0;
    govern(&home, MAIN);
    grant(&home, ALICE, &[Ability::Approve], GrantTarget::Branch(MAIN));
    let id = EntityId::new(TableId::new(93), 777, 0);
    let rights = Rights::of(&[Ability::Custom(OVERRIDE)]);
    let lapses = Timestamp::from_unix_micros(2_000_000);
    let bypass = Grant::allow(id, principal(ALICE), rights, GrantTarget::Branch(MAIN));
    home.act(MAIN, |tx| tx.grant(&bypass.expiring_at(lapses)))
        .unwrap();
    let migrate = |tx: &mut worth_relational::Tx| {
        if lapsing {
            clock.advance(Duration::from_secs(2)).unwrap();
        }
        tx.put(item, NAME, vec![Value::text("moved")])
    };
    home.with_program_transition(principal(ALICE), MAIN, migrate)
        .map(drop)
}

#[test]
fn a_program_transition_bypasses_a_gate_only_while_the_bypass_holds_as_it_commits() {
    transition_bypassing(false).unwrap();
    let lapsed = transition_bypassing(true);
    assert!(
        matches!(
            lapsed,
            Err(Error::GateRefused {
                gate: NO_BAD,
                reason: None,
                subject: None
            })
        ),
        "{lapsed:?}"
    );
}
