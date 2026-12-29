//! Council soundness traps on the commit path: stale reads, undo ABA,
//! memo versus revocation, revocation versus write, historical views after
//! a revocation, derived lag, replay calling producers, and merges that
//! could silently overwrite a concurrent edit.

use std::sync::atomic::Ordering;

use cad_graph_court::{face_box, AREA, BOUNDS, READER, READER_GRANT, TAG};
use worth_authz::Ability;
use worth_home::{ForkNote, MergeOptions};
use worth_relational::{ConflictReason, DurabilityPolicy, Error, Resolutions, Side, MAIN};
use worth_value::Value;

use super::court_home::{conflict, person, Court};
use super::unbounded_work;

#[test]
fn a_commit_built_on_a_stale_read_is_refused() {
    let court = Court::new();
    let (read, written) = (court.face(1), court.face(2));
    let mut tx = court.home.begin(MAIN, None).unwrap();
    let seen = tx.get(read, TAG).unwrap();
    tx.put(written, TAG, seen.unwrap()).unwrap();
    court
        .home
        .act(MAIN, |tx| tx.put(read, TAG, vec![Value::Int(9)]))
        .unwrap();
    assert_eq!(
        conflict(court.home.commit(tx)),
        ConflictReason::ReadSetChanged
    );
    assert_eq!(court.tag_of(written), Some(2));
}

#[test]
fn an_undo_that_restores_the_same_head_content_still_refuses_as_rewound() {
    let court = Court::new();
    let face = court.face(1);
    let mut tx = court.home.begin(MAIN, None).unwrap();
    tx.get(face, TAG).unwrap();
    tx.put(face, BOUNDS, face_box(0, 5)).unwrap();
    court
        .home
        .act(MAIN, |tx| tx.put(face, TAG, vec![Value::Int(2)]))
        .unwrap();
    court
        .home
        .undo(&court.home.expected_head(MAIN).unwrap(), None)
        .unwrap();
    assert_eq!(court.tag_of(face), Some(1));
    assert_eq!(conflict(court.home.commit(tx)), ConflictReason::Rewound);
}

#[test]
fn a_memo_written_after_a_revocation_discloses_nothing_and_restores_nothing() {
    let court = Court::new();
    let face = court.face(1);
    court
        .home
        .memo_put(face, TAG, Some(vec![Value::Int(1)]))
        .unwrap();
    court.revoke(READER_GRANT);
    court
        .home
        .memo_put(face, TAG, Some(vec![Value::Int(2)]))
        .unwrap();
    assert_eq!(
        court.home.memo(face, TAG, |_| true).unwrap(),
        Some(vec![Value::Int(2)])
    );
    assert!(court
        .home
        .view(MAIN, READER, None)
        .unwrap()
        .get(face, TAG)
        .unwrap()
        .is_none());
}

#[test]
fn a_write_admitted_before_a_concurrent_revocation_is_refused() {
    let court = Court::new();
    let face = court.face(1);
    let writer = person(1);
    let grant = court.admit(writer, &[Ability::Read, Ability::Write]);
    let mut tx = court.home.begin(MAIN, Some(writer.into())).unwrap();
    tx.put(face, TAG, vec![Value::Int(5)]).unwrap();
    court.revoke(grant);
    assert_eq!(
        conflict(court.home.commit(tx)),
        ConflictReason::ReadSetChanged
    );
    assert_eq!(court.tag_of(face), Some(1));
}

#[test]
fn a_historical_view_obeys_a_revocation_made_after_its_commit() {
    let court = Court::new();
    let face = court.face(1);
    let then = court.home.branch(MAIN).unwrap().head();
    assert!(court
        .home
        .view(MAIN, READER, Some(then))
        .unwrap()
        .get(face, TAG)
        .unwrap()
        .is_some());
    court.revoke(READER_GRANT);
    assert!(court
        .home
        .view(MAIN, READER, Some(then))
        .unwrap()
        .get(face, TAG)
        .unwrap()
        .is_none());
}

#[test]
fn derived_outputs_never_lag_their_inputs_across_rebase_and_undo() {
    let court = Court::new();
    let (first, second) = (court.face(1), court.face(2));
    let area = |face| {
        court
            .home
            .begin(MAIN, None)
            .unwrap()
            .get(face, AREA)
            .unwrap()
    };
    let mut tx = court.home.begin(MAIN, None).unwrap();
    tx.put(first, BOUNDS, [0, 0, 0, 3, 4, 1].map(Value::Int).to_vec())
        .unwrap();
    court
        .home
        .act(MAIN, |tx| {
            tx.put(second, BOUNDS, [0, 0, 0, 5, 6, 1].map(Value::Int).to_vec())
        })
        .unwrap();
    assert!(court.home.commit(tx).is_committed());
    assert_eq!(
        (area(first), area(second)),
        (Some(vec![Value::Int(12)]), Some(vec![Value::Int(30)]))
    );
    court
        .home
        .undo(&court.home.expected_head(MAIN).unwrap(), None)
        .unwrap();
    assert_eq!(area(first), Some(vec![Value::Int(64)]));
}

#[test]
fn recovery_replays_derived_outputs_without_calling_a_producer() {
    let court = Court::new();
    let early = court.face(1);
    court.home.checkpoint().unwrap();
    let late = court.face(2);
    let before = court.producer_calls();
    let court = court.crash_and_reopen();
    assert_eq!(court.producer_calls(), before);
    let mut tx = court.home.begin(MAIN, None).unwrap();
    assert_eq!(tx.get(early, AREA).unwrap(), Some(vec![Value::Int(64)]));
    assert_eq!(tx.get(late, AREA).unwrap(), Some(vec![Value::Int(64)]));
    assert_eq!(court.calls.load(Ordering::SeqCst), before);
}

#[test]
fn a_merge_surfaces_a_concurrent_edit_instead_of_overwriting_it() {
    let court = Court::new();
    let (contested, other) = (court.face(1), court.face(2));
    let fork = court
        .home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let on_main = {
        let mut tx = court.home.begin(MAIN, None).unwrap();
        tx.put(contested, TAG, vec![Value::Int(100)]).unwrap();
        tx
    };
    let on_fork = {
        let mut tx = court.home.begin(fork, None).unwrap();
        tx.put(contested, TAG, vec![Value::Int(200)]).unwrap();
        tx.put(other, BOUNDS, face_box(0, 7)).unwrap();
        tx
    };
    assert!(court.home.commit(on_main).is_committed() && court.home.commit(on_fork).is_committed());
    let preview = court
        .home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(
        (preview.conflicts[0].entity(), preview.conflicts[0].aspect()),
        (contested, TAG)
    );
    assert!(matches!(
        court
            .home
            .merge_branch(MAIN, fork, &MergeOptions::default(), None),
        Err(Error::MergeConflicts { conflicts: 1 })
    ));
    assert_eq!(court.tag_of(contested), Some(100));
    assert_eq!(
        court
            .home
            .begin(MAIN, None)
            .unwrap()
            .get(other, BOUNDS)
            .unwrap(),
        Some(face_box(0, 2))
    );
    let mut resolutions = Resolutions::new();
    resolutions.choose(&preview.conflicts[0], Side::Target);
    let expected = Some(
        court
            .home
            .preview_merge(MAIN, fork, &resolutions, &unbounded_work())
            .unwrap()
            .proposal
            .digest(),
    );
    court
        .home
        .merge_branch(
            MAIN,
            fork,
            &MergeOptions {
                resolutions,
                expected,
                ..MergeOptions::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(court.tag_of(contested), Some(100));
    assert_eq!(
        court
            .home
            .begin(MAIN, None)
            .unwrap()
            .get(other, BOUNDS)
            .unwrap(),
        Some(face_box(0, 7))
    );
}
