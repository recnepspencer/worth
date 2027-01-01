//! Keyed runs execute at most once per key, bound to the principal and the
//! request that first used it, through undo and reopen; receipts older than
//! the durable retention watermark answer as unknown. Schedules fire under
//! the defining principal's rights as they stand at each firing.

use std::time::Duration;

use cad_graph_court::TAG;
use worth_authz::Ability;
use worth_home::{Home, KeyedOutcome, KeyedRun};
use worth_id::{EntityId, TableId};
use worth_relational::{Error, ScheduleSpec, MAIN};
use worth_signal::{MissedTicks, Temporal, TickSpan};
use worth_value::{Timestamp, Value};

use super::court_home::Court;

const ALICE: EntityId = EntityId::new(TableId::new(99), 7, 0);
const BOB: EntityId = EntityId::new(TableId::new(99), 8, 0);

fn run(principal: EntityId, key: u8, request: u8, issued: i64) -> KeyedRun {
    KeyedRun::new(
        MAIN,
        principal.into(),
        [key; 32],
        [request; 32],
        Timestamp::from_unix_micros(issued),
    )
}

/// Runs a keyed bump of `face`'s tag by one, counting executions.
fn bump(home: &Home, keyed: KeyedRun, face: EntityId, runs: &mut u32) -> KeyedOutcome<()> {
    home.run_with_key(keyed, None, |tx, _| {
        *runs += 1;
        let tag = match tx
            .get(face, TAG)?
            .and_then(|fields| fields.first().cloned())
        {
            Some(Value::Int(tag)) => tag,
            _ => 0,
        };
        tx.put(face, TAG, vec![Value::Int(tag + 1)])
    })
    .unwrap()
}

#[test]
fn a_retried_keyed_run_replays_without_running_its_writes_again() {
    let court = Court::new();
    court.admit(ALICE, &[Ability::Read, Ability::Write]);
    let face = court.face(1);
    let mut runs = 0;
    let first = bump(&court.home, run(ALICE, 1, 1, 10), face, &mut runs);
    assert!(matches!(first, KeyedOutcome::Executed((), _)));
    let again = bump(&court.home, run(ALICE, 1, 1, 10), face, &mut runs);
    assert!(
        matches!(again, KeyedOutcome::Replayed { issued, .. } if issued == Timestamp::from_unix_micros(10))
    );
    assert_eq!(court.tag_of(face), Some(2), "the bump applied once");
}

#[test]
fn a_key_reused_by_another_principal_or_for_another_request_conflicts() {
    let court = Court::new();
    court.admit(ALICE, &[Ability::Read, Ability::Write]);
    court.admit(BOB, &[Ability::Read, Ability::Write]);
    let face = court.face(1);
    let mut runs = 0;
    bump(&court.home, run(ALICE, 2, 1, 10), face, &mut runs);
    let stolen = bump(&court.home, run(BOB, 2, 1, 10), face, &mut runs);
    assert!(matches!(stolen, KeyedOutcome::Conflict));
    let changed = bump(&court.home, run(ALICE, 2, 9, 10), face, &mut runs);
    assert!(matches!(changed, KeyedOutcome::Conflict));
    assert_eq!(court.tag_of(face), Some(2));
}

#[test]
fn a_stated_precondition_is_part_of_the_request_a_key_is_bound_to() {
    let court = Court::new();
    court.admit(ALICE, &[Ability::Read, Ability::Write]);
    let face = court.face(1);
    let with_field = |expected: i64| {
        let keyed = run(ALICE, 3, 1, 10).expect_cell(face, TAG, vec![Value::Int(expected)]);
        court
            .home
            .run_with_key(keyed, None, |tx, _| {
                tx.put(face, TAG, vec![Value::Int(expected + 10)])
            })
            .unwrap()
    };
    assert!(matches!(with_field(1), KeyedOutcome::Executed(..)));
    assert!(matches!(with_field(1), KeyedOutcome::Replayed { .. }));
    assert!(matches!(with_field(11), KeyedOutcome::Conflict));
}

#[test]
fn repeated_contenders_see_in_flight_until_the_owner_commits_then_replay() {
    let court = Court::new();
    court.admit(ALICE, &[Ability::Read, Ability::Write]);
    let face = court.face(1);
    let keyed = run(ALICE, 4, 1, 10);
    let before = court.home.branch(MAIN).unwrap().head();
    let mut runs = 0;
    let outer = court
        .home
        .run_with_key(keyed.clone(), None, |tx, _| {
            runs += 1;
            // Both retries finish while the original action still holds the key.
            for attempt in 2..=3 {
                let retry = bump(&court.home, keyed.clone(), face, &mut runs);
                assert!(
                    matches!(retry, KeyedOutcome::InFlight),
                    "attempt {attempt}: {retry:?}"
                );
                assert_eq!(runs, 1);
            }
            tx.put(face, TAG, vec![Value::Int(40)])
        })
        .unwrap();
    assert!(matches!(outer, KeyedOutcome::Executed(..)));
    let replay = bump(&court.home, keyed, face, &mut runs);
    assert!(matches!(replay, KeyedOutcome::Replayed { .. }));
    assert_eq!(runs, 1);
    assert_eq!(court.tag_of(face), Some(40));
    court
        .home
        .undo(&court.home.branch_head(MAIN).unwrap(), None)
        .unwrap();
    assert_eq!(court.home.branch(MAIN).unwrap().head(), before);
}

#[test]
fn a_refused_action_releases_its_key_without_publishing() {
    let court = Court::new();
    court.admit(ALICE, &[Ability::Read, Ability::Write]);
    let face = court.face(1);
    let keyed = run(ALICE, 4, 1, 10);
    let refusal = Error::Invariant {
        name: "tag",
        entity: face,
    };
    let refused = court.home.run_with_key(keyed.clone(), None, |tx, _| {
        tx.put(face, TAG, vec![Value::Int(40)])?;
        Err::<(), _>(refusal.clone())
    });
    assert_eq!(refused.unwrap_err(), refusal);
    assert_eq!(court.tag_of(face), Some(1));
    let mut runs = 0;
    let retry = bump(&court.home, keyed, face, &mut runs);
    assert!(matches!(retry, KeyedOutcome::Executed(..)));
    assert_eq!(runs, 1);
    assert_eq!(court.tag_of(face), Some(2));
}

#[test]
fn a_keyed_receipt_survives_an_undo_of_the_commit_that_wrote_it() {
    let court = Court::new();
    court.admit(ALICE, &[Ability::Read, Ability::Write]);
    let face = court.face(1);
    let mut runs = 0;
    bump(&court.home, run(ALICE, 5, 1, 10), face, &mut runs);
    court
        .home
        .undo(&court.home.branch_head(MAIN).unwrap(), None)
        .unwrap();
    assert_eq!(court.tag_of(face), Some(1), "the undo rewound the bump");
    let retried = bump(&court.home, run(ALICE, 5, 1, 10), face, &mut runs);
    assert!(matches!(retried, KeyedOutcome::Replayed { .. }));
    assert_eq!(
        court.tag_of(face),
        Some(1),
        "a retry never re-applies an undone run"
    );
}

#[test]
fn a_key_issued_before_the_durable_watermark_with_no_receipt_is_unknown() {
    let court = Court::new();
    court.admit(ALICE, &[Ability::Read, Ability::Write]);
    let face = court.face(1);
    let mut runs = 0;
    bump(&court.home, run(ALICE, 6, 1, 10), face, &mut runs);
    bump(&court.home, run(ALICE, 7, 1, 90), face, &mut runs);
    let retired = court
        .home
        .retire_keyed_runs(Timestamp::from_unix_micros(50))
        .unwrap();
    assert_eq!(retired, 1);
    let court = court.crash_and_reopen();
    assert_eq!(
        court.home.idempotency_retention_watermark().unwrap(),
        Some(Timestamp::from_unix_micros(50))
    );
    let old = bump(&court.home, run(ALICE, 6, 1, 10), face, &mut runs);
    assert!(matches!(old, KeyedOutcome::IdempotencyUnknown));
    let kept = bump(&court.home, run(ALICE, 7, 1, 90), face, &mut runs);
    assert!(matches!(kept, KeyedOutcome::Replayed { .. }));
    let fresh = bump(&court.home, run(ALICE, 8, 1, 60), face, &mut runs);
    assert!(matches!(fresh, KeyedOutcome::Executed(..)));
    assert_eq!(court.tag_of(face), Some(4));
}

#[test]
fn a_replay_and_an_unknown_key_never_run_the_action() {
    let court = Court::new();
    court.admit(ALICE, &[Ability::Read, Ability::Write]);
    let face = court.face(1);
    let mut runs = 0;
    bump(&court.home, run(ALICE, 9, 1, 10), face, &mut runs);
    assert_eq!(runs, 1);
    let replayed = bump(&court.home, run(ALICE, 9, 1, 10), face, &mut runs);
    assert!(matches!(replayed, KeyedOutcome::Replayed { .. }));
    let conflicted = bump(&court.home, run(ALICE, 9, 2, 10), face, &mut runs);
    assert!(matches!(conflicted, KeyedOutcome::Conflict));
    court
        .home
        .retire_keyed_runs(Timestamp::from_unix_micros(50))
        .unwrap();
    let unknown = bump(&court.home, run(ALICE, 10, 1, 20), face, &mut runs);
    assert!(matches!(unknown, KeyedOutcome::IdempotencyUnknown));
    assert_eq!(runs, 1, "only the first run executed the action");
}

#[test]
fn an_identical_retry_of_a_fixed_id_insert_under_a_precondition_replays() {
    let court = Court::new();
    court.admit(ALICE, &[Ability::Read, Ability::Write]);
    let face = court.face(1);
    let fixed = EntityId::new(cad_graph_court::FACE, 777, 0);
    let keyed = || run(ALICE, 11, 1, 10).expect_cell(face, TAG, vec![Value::Int(1)]);
    let insert = |tx: &mut worth_relational::Tx| {
        tx.insert(fixed, 0, cad_graph_court::SCOPE)?;
        tx.put(fixed, TAG, vec![Value::Int(5)])?;
        tx.put(face, TAG, vec![Value::Int(2)])
    };
    let first = court
        .home
        .run_with_key(keyed(), None, |tx, _| insert(tx))
        .unwrap();
    assert!(matches!(first, KeyedOutcome::Executed(..)));
    let again = court
        .home
        .run_with_key(keyed(), None, |tx, _| insert(tx))
        .unwrap();
    assert!(matches!(again, KeyedOutcome::Replayed { .. }), "{again:?}");
}

const STAMPER: u64 = 21;

fn every_second(slot: u64) -> ScheduleSpec {
    ScheduleSpec::new(
        EntityId::new(TableId::new(60), slot, 0),
        Temporal::Interval {
            period: TickSpan::new(1_000_000).unwrap(),
            missed: MissedTicks::CollapseToOne,
        },
        STAMPER,
    )
}

#[test]
fn a_schedule_fires_under_its_definers_rights_and_a_revocation_refuses_it_terminally() {
    let court = Court::new();
    let grant = court.admit(BOB, &[Ability::Read, Ability::Write]);
    let face = court.face(1);
    court
        .home
        .register_action(STAMPER, move |tx, occurrence| {
            let at = occurrence.ordinal() as i64;
            tx.put(face, TAG, vec![Value::Int(100 + at)])
        })
        .unwrap();
    let mut tx = court.home.begin(MAIN, Some(BOB.into())).unwrap();
    tx.define_schedule(every_second(1)).unwrap();
    court.home.commit(tx).into_result().unwrap();
    court.home.fire_due(MAIN).unwrap();

    court.clock.advance(Duration::from_secs(1)).unwrap();
    let fired = court.home.fire_due(MAIN).unwrap();
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].refused, None, "Bob may still write");
    assert_eq!(court.tag_of(face), Some(101));

    court.revoke(grant);
    court.clock.advance(Duration::from_secs(1)).unwrap();
    let refused = court.home.fire_due(MAIN).unwrap();
    assert_eq!(refused.len(), 1);
    assert!(matches!(
        refused[0].refused,
        Some(worth_relational::Error::Authz(_))
    ));
    assert_eq!(
        court.tag_of(face),
        Some(101),
        "the refused firing wrote nothing"
    );
    assert!(
        court.home.fire_due(MAIN).unwrap().is_empty(),
        "the refused occurrence is not fired again"
    );
}
