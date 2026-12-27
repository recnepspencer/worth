//! Every commit runs one staged pipeline, states its preconditions as
//! recorded reads, refuses effects where they could be lost, and fences
//! what it probed even when the probe found nothing: an empty spatial box
//! or an entity with no adjacency.

use cad_graph_court::{BOUNDS, FACE, SCOPE, TAG};
use worth_home::ForkNote;
use worth_id::EntityId;
use worth_ptree::Aabb;
use worth_relational::{
    CommitStage, ConflictReason, DurabilityPolicy, EffectIntent, EffectPayload, Error, MAIN,
};
use worth_value::{InlineBytes, Value};

use super::court_home::{conflict, Court};

const ADJACENT: u32 = cad_graph_court::ADJACENT;

fn tagged(tx: &mut worth_relational::Tx, face: EntityId, tag: i64) -> Result<(), Error> {
    tx.put(face, TAG, vec![Value::Int(tag)])
}

fn intent() -> EffectIntent {
    EffectIntent {
        destination: 3,
        operation: 1,
        payload: EffectPayload::Inline(InlineBytes::from_array(&[1])),
        max_sends: None,
    }
}

#[test]
fn a_commit_runs_every_stage_in_pipeline_order_and_ends_with_the_root_swap() {
    let court = Court::new();
    let face = court.face(1);
    let (_, receipt) = court.home.act(MAIN, |tx| tagged(tx, face, 2)).unwrap();
    assert_eq!(
        receipt.stages(),
        [
            CommitStage::ApplyEdits,
            CommitStage::UpdateIndirectIndexKeysAndDerivedViews,
            CommitStage::RunConstraintsAndInvariants,
            CommitStage::SettleRemainingRequiredOutputs,
            CommitStage::CompareAndSwapRoot,
        ]
    );
}

#[test]
fn an_expected_stamp_admits_the_commit_only_while_the_entity_is_unchanged() {
    let court = Court::new();
    let face = court.face(1);
    let seen = court
        .home
        .view(MAIN, cad_graph_court::READER, None)
        .unwrap()
        .stamp(face)
        .unwrap();
    assert!(seen.is_some(), "a visible face has a stamp");

    let mut tx = court.home.begin(MAIN, None).unwrap();
    tx.expect_stamp(face, seen);
    tagged(&mut tx, face, 2).unwrap();
    court
        .home
        .commit(tx)
        .into_result()
        .expect("the stamp still holds");

    let mut stale = court.home.begin(MAIN, None).unwrap();
    stale.expect_stamp(face, seen);
    tagged(&mut stale, face, 3).unwrap();
    assert!(matches!(
        court.home.commit(stale).into_result(),
        Err(Error::ExpectationFailed { entity }) if entity == face
    ));
}

#[test]
fn an_expected_stamp_read_before_a_racing_commit_refuses_at_the_fence() {
    let court = Court::new();
    let (face, other) = (court.face(1), court.face(2));
    let seen = court
        .home
        .view(MAIN, cad_graph_court::READER, None)
        .unwrap()
        .stamp(face)
        .unwrap();
    let mut slow = court.home.begin(MAIN, None).unwrap();
    slow.expect_stamp(face, seen);
    tagged(&mut slow, other, 9).unwrap();
    court.home.act(MAIN, |tx| tagged(tx, face, 5)).unwrap();
    assert_eq!(
        conflict(court.home.commit(slow)),
        ConflictReason::ReadSetChanged
    );
}

#[test]
fn an_expected_field_refuses_a_commit_when_the_field_holds_another_value() {
    let court = Court::new();
    let face = court.face(1);
    let mut wrong = court.home.begin(MAIN, None).unwrap();
    wrong.expect_cell(face, TAG, vec![Value::Int(7)]);
    tagged(&mut wrong, face, 2).unwrap();
    assert!(matches!(
        court.home.commit(wrong).into_result(),
        Err(Error::ExpectationFailed { .. })
    ));
    let mut right = court.home.begin(MAIN, None).unwrap();
    right.expect_cell(face, TAG, vec![Value::Int(1)]);
    tagged(&mut right, face, 2).unwrap();
    court
        .home
        .commit(right)
        .into_result()
        .expect("the field holds 1");
}

#[test]
fn an_effect_declared_on_an_open_gesture_or_a_memory_only_branch_is_refused() {
    let court = Court::new();
    let face = court.face(1);
    let gesture = court.home.begin_gesture(MAIN, None).unwrap();
    let refused = court.home.act(gesture, |tx| {
        tx.enqueue_effect(intent());
        tagged(tx, face, 2)
    });
    assert!(matches!(refused, Err(Error::EffectPosture { branch }) if branch == gesture));

    let scratch = court
        .home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let refused = court.home.act(scratch, |tx| {
        tx.enqueue_effect(intent());
        tagged(tx, face, 3)
    });
    assert!(matches!(refused, Err(Error::EffectPosture { .. })));
    assert!(
        court.home.effects().unwrap().is_empty(),
        "no effect entered the ledger"
    );
}

#[test]
fn an_empty_spatial_probe_conflicts_with_a_racing_commit_that_fills_the_box() {
    let court = Court::new();
    let face = court.face(1);
    let far = Aabb::new([500, 500, 0], [520, 520, 4]).unwrap();
    let mut slow = court.home.begin(MAIN, None).unwrap();
    assert!(slow.spatial(BOUNDS, &far).unwrap().is_empty());
    tagged(&mut slow, face, 2).unwrap();
    court
        .home
        .act(MAIN, |tx| {
            let filler = tx.create(FACE, 0, SCOPE)?;
            let corners = [505, 505, 0, 510, 510, 2].map(Value::Int);
            tx.put(filler, BOUNDS, corners.to_vec())
        })
        .unwrap();
    assert_eq!(
        conflict(court.home.commit(slow)),
        ConflictReason::ReadSetChanged
    );
}

#[test]
fn a_spatial_probe_elsewhere_lets_an_unrelated_racing_commit_through() {
    let court = Court::new();
    let (face, other) = (court.face(1), court.face(2));
    let far = Aabb::new([500, 500, 0], [520, 520, 4]).unwrap();
    let mut slow = court.home.begin(MAIN, None).unwrap();
    slow.spatial(BOUNDS, &far).unwrap();
    tagged(&mut slow, face, 2).unwrap();
    court.home.act(MAIN, |tx| tagged(tx, other, 8)).unwrap();
    court
        .home
        .commit(slow)
        .into_result()
        .expect("the box is still empty");
}

#[test]
fn reading_empty_adjacency_conflicts_with_a_racing_edge() {
    let court = Court::new();
    let (lonely, neighbour) = (court.face(1), court.face(2));
    let mut slow = court.home.begin(MAIN, None).unwrap();
    assert!(slow.targets(ADJACENT, lonely).unwrap().is_empty());
    tagged(&mut slow, lonely, 4).unwrap();
    court
        .home
        .act(MAIN, |tx| tx.relate(ADJACENT, lonely, neighbour))
        .unwrap();
    assert_eq!(
        conflict(court.home.commit(slow)),
        ConflictReason::ReadSetChanged
    );
}

#[test]
fn editing_a_tag_does_not_fence_unread_adjacency() {
    let court = Court::new();
    let (face, neighbour) = (court.face(1), court.face(2));
    let mut slow = court.home.begin(MAIN, None).unwrap();
    tagged(&mut slow, face, 4).unwrap();
    court
        .home
        .act(MAIN, |tx| tx.relate(ADJACENT, face, neighbour))
        .unwrap();
    court.home.commit(slow).into_result().unwrap();
    assert_eq!(court.tag_of(face), Some(4));
    let mut read = court.home.begin(MAIN, None).unwrap();
    assert_eq!(read.targets(ADJACENT, face).unwrap(), [neighbour]);
}

#[test]
fn repeated_change_reads_do_not_allocate_another_batch() {
    let court = Court::new();
    let mut tx = court.home.begin(MAIN, None).unwrap();
    for tag in 0..32 {
        let row = tx.create(FACE, 0, SCOPE).unwrap();
        tagged(&mut tx, row, tag).unwrap();
    }
    let changes = || tx.branch_draft().changes().unwrap();
    let (first, cold) = cad_graph_court::allocations_during(changes);
    let (again, warm) = cad_graph_court::allocations_during(changes);
    assert_eq!(first, again);
    assert!(first.len() >= 32);
    assert!(warm.bytes * 10 < cold.bytes, "{cold:?} then {warm:?}");
}
