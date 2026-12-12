//! Compare the signed lists proved by GroupVectors with results from actual
//! measured roots. A negative count is a refusal, never an empty answer.

use super::super::co_disclosure_world::HIDDEN;
use super::super::fixture::{admit, clock, open, principal};
use super::super::group_summary::{insert, schema, setup, total, view, BUCKET, PRICE};
use super::lean_vector;
use worth_authz::Ability;
use worth_id::{EntityId, SchemaAspectId};
use worth_relational::{Error, Home, ReadView, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

const GROUPS: &str = include_str!("../../../../../proofs/lean/relational/GroupVectors.lean");

fn compare(name: &str, pairs: &[[i128; 2]]) {
    assert_eq!(pairs.as_flattened(), lean_vector::<i128>(GROUPS, name));
}

fn current(home: &Home, owner: EntityId, bucket: i64) -> [i128; 2] {
    let (n, sum) = total(home, owner, bucket);
    [i128::from(n), sum]
}

fn retained(head: &ReadView, pin: &ReadView, owner: EntityId) -> [i128; 2] {
    match head.group_total(pin, 0, owner, 7) {
        Ok((n, sum)) => [i128::from(n), sum],
        Err(Error::UnknownEntity(id)) if id == owner => [-2, 0],
        Err(Error::SnapshotStale(id)) if id == pin.commit() => [-3, 0],
        other => panic!("unexpected group outcome {other:?}"),
    }
}

fn add(home: &Home, owner: EntityId, amount: i64) -> EntityId {
    home.act(MAIN, |tx| insert(tx, owner, 7, amount)).unwrap().0
}

fn ordered_amounts(extra: usize, reverse: bool) -> [i128; 2] {
    let (home, owner) = setup(&RamDisk::new());
    let mut amounts = vec![0, i64::MIN, i64::MAX, 1];
    amounts.resize(amounts.len() + extra, 0);
    if reverse {
        amounts.reverse();
    }
    for batch in amounts.chunks(if reverse { 16 } else { 32 }) {
        home.act(MAIN, |tx| {
            for &amount in batch {
                insert(tx, owner, 7, amount)?;
            }
            Ok(())
        })
        .unwrap();
    }
    current(&home, owner, 7)
}

#[test]
fn signed_group_cancellation_preserves_zero_members_and_wide_intermediates() {
    let (home, owner) = setup(&RamDisk::new());
    let empty = current(&home, owner, 7);
    let zero_member = add(&home, owner, 0);
    let zero = current(&home, owner, 7);
    let minimum = add(&home, owner, i64::MIN);
    add(&home, owner, i64::MAX);
    add(&home, owner, 1);
    let full = current(&home, owner, 7);
    home.act(MAIN, |tx| tx.delete(minimum)).unwrap();
    let wide = current(&home, owner, 7);
    home.act(MAIN, |tx| tx.delete(zero_member)).unwrap();
    let without_zero = current(&home, owner, 7);
    add(&home, owner, -1);
    compare(
        "arithmeticVector",
        &[
            empty,
            zero,
            full,
            ordered_amounts(0, true),
            wide,
            without_zero,
            current(&home, owner, 7),
        ],
    );
    // 68 members exceed the tree's 32-entry leaf limit in both orders.
    compare(
        "shapeVector",
        &[ordered_amounts(64, false), ordered_amounts(64, true)],
    );
}

fn two_members(disk: &RamDisk) -> (Home, EntityId, EntityId) {
    let (home, owner) = setup(disk);
    let older = add(&home, owner, 100);
    add(&home, owner, -60);
    (home, owner, older)
}

#[test]
fn cold_group_replay_replaces_the_old_bucket_and_price_once() {
    let disk = RamDisk::new();
    let (home, owner, older) = two_members(&disk);
    let before = current(&home, owner, 7);
    home.act(MAIN, |tx| tx.put(older, PRICE, vec![Value::Int(70)]))
        .unwrap();
    let edited = current(&home, owner, 7);
    let memo = SchemaAspectId::new(13);
    home.act(MAIN, |tx| tx.put(older, memo, vec![Value::Int(9)]))
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock());
    let cold = current(&home, owner, 7);
    home.act(MAIN, |tx| {
        tx.put(older, BUCKET, vec![Value::Int(8)])?;
        tx.put(older, PRICE, vec![Value::Int(-12)])
    })
    .unwrap();
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &clock());
    compare(
        "replayVector",
        &[
            before,
            edited,
            cold,
            current(&home, owner, 7),
            current(&home, owner, 8),
        ],
    );
}

#[test]
fn retained_group_reads_need_the_older_edge_and_current_scope() {
    let (home, owner, older) = two_members(&RamDisk::new());
    let pin = view(&home);
    let original = retained(&pin, &pin, owner);
    home.act(MAIN, |tx| tx.put(older, PRICE, vec![Value::Int(70)]))
        .unwrap();
    let edited = current(&home, owner, 7);
    let historical = retained(&view(&home), &pin, owner);
    home.act(MAIN, |tx| tx.delete(older)).unwrap();
    let remaining = current(&home, owner, 7);
    let deleted = retained(&view(&home), &pin, owner);

    let (home, owner, _) = two_members(&RamDisk::new());
    admit(&home, principal(2), HIDDEN, &[Ability::Read]);
    let origin = view(&home);
    home.act(MAIN, |tx| tx.move_scope(owner, HIDDEN)).unwrap();
    let denied = retained(&view(&home), &origin, owner);
    let destination = home.view(MAIN, principal(2), None).unwrap();
    compare(
        "pinVector",
        &[
            original,
            edited,
            historical,
            remaining,
            deleted,
            denied,
            retained(&destination, &destination, owner),
        ],
    );
}

#[test]
fn floor_coverage_after_rollback_repair_and_reconciliation() {
    use super::super::group_summary::floor::{protected, seeded};
    let lean = include_str!("../../../../../proofs/lean/relational/GroupFloor.lean");
    let disk = RamDisk::new();
    let (home, owner, [_, hold, _]) = seeded(&disk);
    drop(home);
    let old = open(&disk, schema(), &clock());
    old.act(MAIN, |tx| tx.put(hold, PRICE, vec![Value::Int(-101)]))
        .unwrap();
    drop(old);
    let home = open(&disk, protected(), &clock());
    let observe = || {
        [
            total(&home, owner, 7).1,
            i128::from(home.reconciliation_status().unwrap().all_reconciled),
        ]
    };
    let written = observe();
    home.act(MAIN, |tx| tx.put(hold, PRICE, vec![Value::Int(-100)]))
        .unwrap();
    let repaired = observe();
    home.reconcile_branch(MAIN).unwrap();
    assert_eq!(
        [written, repaired, observe()].as_flattened(),
        lean_vector::<i128>(lean, "releaseVector")
    );
}

#[test]
fn pocket_floor_vectors_preserve_member_images_and_check_combined_groups() {
    use super::super::group_summary::floor::seeded;
    use worth_relational::{
        no_note, CommitOutcome, ConflictReason, DurabilityPolicy, MergeOptions,
    };
    let lean = include_str!("../../../../../proofs/lean/relational/GroupFloor.lean");
    let [credit,hold,shifted,compensated,a,b,illegal,c,d,legal,positive,debit,departed]: [i64;13] =
        lean_vector(lean,"floorVector").try_into().unwrap();
    let (home, owner, [first, second, _]) = seeded(&RamDisk::new());
    assert_eq!(total(&home, owner, 7), (3, i128::from(credit + hold)));
    let mut tx = home.begin(MAIN, Some(principal(1))).unwrap();
    tx.put(first, BUCKET, vec![Value::Int(8)]).unwrap();
    assert_eq!(
        tx.group_total(super::super::group_summary::SUM, owner, 7)
            .unwrap(),
        (2, 0)
    );
    tx.put(first, BUCKET, vec![Value::Int(7)]).unwrap();
    tx.enqueue_effect(super::super::effect_ledger::intent(8));
    home.act(MAIN, |tx| {
        tx.put(first, PRICE, vec![Value::Int(shifted)])?;
        tx.put(second, PRICE, vec![Value::Int(compensated)])
    })
    .unwrap();
    assert_eq!(total(&home, owner, 7), (3, i128::from(credit + hold)));
    assert!(matches!(
        home.commit(tx),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
    ));
    for (left, right, expected) in [(a, b, illegal), (c, d, legal)] {
        let (home, owner, [_, x, y]) = seeded(&RamDisk::new());
        let fork = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
            .unwrap();
        home.act(fork, |tx| tx.put(x, PRICE, vec![Value::Int(left)]))
            .unwrap();
        home.act(MAIN, |tx| tx.put(y, PRICE, vec![Value::Int(right)]))
            .unwrap();
        let result = home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
        if expected < 0 {
            assert!(matches!(result, Err(Error::RuleViolated { .. })));
        } else {
            result.unwrap();
            assert_eq!(total(&home, owner, 7).1, i128::from(expected));
        }
    }
    let (home, _, [x, y, _]) = seeded(&RamDisk::new());
    home.act(MAIN, |tx| {
        tx.put(x, PRICE, vec![Value::Int(positive)])?;
        tx.put(y, PRICE, vec![Value::Int(debit)])
    })
    .unwrap();
    let result = home.act(MAIN, |tx| tx.put(x, BUCKET, vec![Value::Int(8)]));
    assert_eq!(
        matches!(result, Err(Error::RuleViolated { .. })),
        departed < 0
    );
}
