//! A contribution is the change a commit actually carried for the field.
//! Repeat each history with its decisive operation reading resident rows,
//! the recovered log, and cold commit pages.

use super::super::fixture::unbounded_work;
use super::super::fixture::{clock, open, schema, NOTE};
use super::{
    fork, merge, set, start, BranchId, CommitId, EntityId, Home, MergeOptions, Resolutions, Value,
    MAIN,
};
use worth_home::ReplayActor;
use worth_relational::{ConflictKind, Side};
use worth_store::RamDisk;

#[derive(Clone, Copy)]
enum Recovery {
    Resident,
    Log,
    Checkpoint,
}

fn histories(scenario: impl Fn(Home, &dyn Fn(Home) -> Home)) {
    for mode in [Recovery::Resident, Recovery::Log, Recovery::Checkpoint] {
        let disk = RamDisk::new();
        let time = clock();
        let reopen = |home: Home| {
            match mode {
                Recovery::Resident => return home,
                Recovery::Log => (),
                Recovery::Checkpoint => {
                    home.checkpoint().unwrap();
                }
            }
            disk.crash();
            drop(home);
            open(&disk, schema(), &time)
        };
        scenario(open(&disk, schema(), &time), &reopen);
    }
}

fn pick(home: &Home, branch: BranchId, id: CommitId) -> CommitId {
    home.cherry_pick(branch, id, ReplayActor::System, None)
        .unwrap();
    head(home, branch)
}

fn head(home: &Home, branch: BranchId) -> CommitId {
    home.branch(branch).unwrap().head()
}

fn total(home: &Home, row: EntityId) -> i64 {
    let fields = home
        .begin(MAIN, None)
        .unwrap()
        .get(row, super::SCORE)
        .unwrap()
        .unwrap();
    let [Value::Int(value)] = fields.as_slice() else {
        panic!("a counter")
    };
    *value
}

fn merge_with_choice(home: &Home, source: BranchId, choices: Resolutions) {
    let preview = home
        .preview_merge(MAIN, source, &choices, &unbounded_work())
        .unwrap();
    assert!(preview.conflicts.is_empty(), "{preview:?}");
    let options = MergeOptions {
        resolutions: choices,
        expected: Some(preview.proposal.digest()),
        ..MergeOptions::default()
    };
    home.merge_branch(MAIN, source, &options, None).unwrap();
}

fn with_note(home: &Home, branch: BranchId, row: EntityId) -> CommitId {
    home.act(branch, |tx| {
        tx.put(row, super::SCORE, vec![Value::Int(5)])?;
        tx.put(row, NOTE, vec![Value::text("received")])
    })
    .unwrap();
    head(home, branch)
}

#[test]
fn merging_independent_relays_of_an_event_in_the_sole_base_preserves_it() {
    histories(|home, reopen| {
        let (row, a) = start(&home, 0);
        let relay = fork(&home, MAIN);
        let event = set(&home, a, row, 5);
        pick(&home, MAIN, event);
        pick(&home, relay, event);
        let b = fork(&home, MAIN);
        merge(&home, MAIN, a, row, 5);
        merge(&home, b, relay, row, 5);
        set(&home, MAIN, row, 6);
        set(&home, b, row, 7);
        merge(&reopen(home), MAIN, b, row, 8);
    });
}

#[test]
fn repicking_on_both_sides_never_subtracts_an_event_in_the_base() {
    histories(|home, reopen| {
        let (row, a) = start(&home, 0);
        let event = with_note(&home, a, row);
        pick(&home, MAIN, event);
        home.act(MAIN, |tx| tx.remove(row, NOTE)).unwrap();
        let b = fork(&home, MAIN);
        for branch in [MAIN, b] {
            let before = head(&home, branch);
            assert_ne!(pick(&home, branch, event), before);
        }
        set(&home, MAIN, row, 6);
        merge(&reopen(home), MAIN, b, row, 6);
    });
}

#[test]
fn forwarding_a_note_only_pick_does_not_forward_its_original_increment() {
    histories(|home, reopen| {
        let (row, a) = start(&home, 0);
        let b = fork(&home, MAIN);
        let event = with_note(&home, a, row);
        pick(&home, b, event);
        home.act(b, |tx| tx.remove(row, NOTE)).unwrap();
        let forwarded = pick(&home, b, event);
        let home = reopen(home);
        pick(&home, MAIN, forwarded);
        assert_eq!(total(&home, row), 0);
        merge(&reopen(home), MAIN, a, row, 5);
    });
}

#[test]
fn a_reverted_pick_can_be_picked_again() {
    histories(|home, reopen| {
        let (row, a) = start(&home, 0);
        let event = set(&home, a, row, 5);
        let picked = pick(&home, MAIN, event);
        home.revert_commit(MAIN, picked, ReplayActor::System, None)
            .unwrap();
        let home = reopen(home);
        assert_eq!(total(&home, row), 0);
        pick(&home, MAIN, event);
        assert_eq!(total(&home, row), 5);
        merge(&reopen(home), MAIN, a, row, 5);
    });
}

#[test]
fn reverting_the_original_and_its_pick_cancels_the_same_increment() {
    histories(|home, reopen| {
        let (row, a) = start(&home, 10);
        let event = set(&home, a, row, 15);
        let picked = pick(&home, MAIN, event);
        home.revert_commit(MAIN, picked, ReplayActor::System, None)
            .unwrap();
        home.revert_commit(a, event, ReplayActor::System, None)
            .unwrap();
        merge(&reopen(home), MAIN, a, row, 10);
    });
}

#[test]
fn independent_offsets_to_an_increment_both_survive() {
    histories(|home, reopen| {
        let (row, a) = start(&home, 10);
        let event = set(&home, a, row, 15);
        pick(&home, MAIN, event);
        set(&home, MAIN, row, 10);
        set(&home, a, row, 10);
        merge(&reopen(home), MAIN, a, row, 5);
    });
}

#[test]
fn a_merge_pick_and_its_second_parent_share_the_same_changes_in_either_order() {
    for parent_first in [false, true] {
        histories(|home, reopen| {
            let (row, a) = start(&home, 10);
            let b = fork(&home, MAIN);
            set(&home, a, row, 13);
            set(&home, b, row, 12);
            merge(&home, b, a, row, 15);
            let joined = head(&home, b);
            if parent_first {
                merge(&home, MAIN, a, row, 13);
                let home = reopen(home);
                pick(&home, MAIN, joined);
                assert_eq!(total(&home, row), 13);
            } else {
                pick(&home, MAIN, joined);
                merge(&reopen(home), MAIN, a, row, 13);
            }
        });
    }
}

#[test]
fn adoption_preserves_a_picked_increment_after_the_gesture_closes() {
    histories(|home, reopen| {
        let (row, a) = start(&home, 0);
        let event = set(&home, a, row, 5);
        let gesture = home.begin_gesture(MAIN, None).unwrap();
        pick(&home, gesture, event);
        home.adopt_gesture(gesture, ReplayActor::System, None)
            .unwrap();
        assert_eq!(total(&home, row), 5);
        merge(&reopen(home), MAIN, a, row, 5);
    });
}

#[test]
fn reapplying_an_undone_merge_keeps_a_subsequent_pick() {
    histories(|home, reopen| {
        let (row, a) = start(&home, 0);
        let event = set(&home, a, row, 5);
        set(&home, MAIN, row, 2);
        merge(&home, MAIN, a, row, 7);
        let joined = head(&home, MAIN);
        home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
        pick(&home, MAIN, event);
        let home = reopen(home);
        home.reapply_undone_merge(MAIN, joined, ReplayActor::System, None)
            .unwrap();
        assert_eq!(total(&home, row), 7);
    });
}

#[test]
fn resolving_a_range_conflict_can_keep_either_side_back_at_the_base() {
    for (target, source, side) in [(95, 100, Side::Target), (100, 95, Side::Source)] {
        histories(|home, reopen| {
            let (row, a) = start(&home, 95);
            let event = set(&home, a, row, 90);
            pick(&home, MAIN, event);
            set(&home, MAIN, row, target);
            set(&home, a, row, source);
            let home = reopen(home);
            let mut choices = Resolutions::new();
            let preview = home
                .preview_merge(MAIN, a, &choices, &unbounded_work())
                .unwrap();
            assert_eq!(preview.conflicts.len(), 1);
            assert_eq!(preview.conflicts[0].kind(), ConflictKind::CounterOutOfRange);
            choices.choose(&preview.conflicts[0], side);
            let review = home
                .preview_merge(MAIN, a, &choices, &unbounded_work())
                .unwrap();
            assert!(review.conflicts.is_empty());
            let options = MergeOptions {
                resolutions: choices,
                expected: Some(review.proposal.digest()),
                ..MergeOptions::default()
            };
            home.merge_branch(MAIN, a, &options, None).unwrap();
            assert_eq!(total(&home, row), 95);
        });
    }
}

#[test]
fn reverting_an_ancestor_restores_its_eligibility_for_a_pick() {
    histories(|home, reopen| {
        let (row, _) = start(&home, 0);
        let event = set(&home, MAIN, row, 5);
        home.revert_commit(MAIN, event, ReplayActor::System, None)
            .unwrap();
        let home = reopen(home);
        assert_eq!(total(&home, row), 0);
        pick(&home, MAIN, event);
        assert_eq!(total(&home, row), 5);
    });
}

#[test]
fn matching_inverses_of_an_increment_in_the_base_apply_once() {
    histories(|home, reopen| {
        let (row, _) = start(&home, 0);
        let event = set(&home, MAIN, row, 5);
        let other = fork(&home, MAIN);
        for branch in [MAIN, other] {
            home.revert_commit(branch, event, ReplayActor::System, None)
                .unwrap();
        }
        merge(&reopen(home), MAIN, other, row, 0);
    });
}

#[test]
fn picking_a_merge_transfers_only_the_missing_origins_of_a_mixed_delta() {
    histories(|home, reopen| {
        let (row, a) = start(&home, 10);
        let b = fork(&home, MAIN);
        let plus = set(&home, a, row, 15);
        set(&home, a, row, 13);
        set(&home, b, row, 11);
        merge(&home, b, a, row, 14);
        let joined = head(&home, b);
        pick(&home, MAIN, plus);
        let home = reopen(home);
        pick(&home, MAIN, joined);
        assert_eq!(total(&home, row), 13);
        merge(&reopen(home), MAIN, a, row, 13);
    });
}

#[test]
fn criss_cross_histories_share_replayed_changes_across_unrelated_writes() {
    histories(|home, reopen| {
        let (row, right) = start(&home, 10);
        set(&home, MAIN, row, 12);
        let left = fork(&home, MAIN);
        set(&home, right, row, 13);
        merge(&home, MAIN, right, row, 15);
        merge(&home, right, left, row, 15);
        for i in 1..=12 {
            let change = set(&home, right, row, 15 + i);
            pick(&home, MAIN, change);
            home.act(right, |tx| {
                tx.put(row, NOTE, vec![Value::text(format!("step {i}"))])
            })
            .unwrap();
        }
        merge(&reopen(home), MAIN, right, row, 27);
    });
}

#[test]
fn a_forwarded_pick_carries_each_counter_independently() {
    histories(|home, reopen| {
        let first = super::labelled(&home, "first", 1);
        let second = super::labelled(&home, "second", 2);
        for row in [first, second] {
            set(&home, MAIN, row, 0);
        }
        let a = fork(&home, MAIN);
        let b = fork(&home, MAIN);
        home.act(a, |tx| {
            tx.put(first, super::SCORE, vec![Value::Int(5)])?;
            tx.put(second, super::SCORE, vec![Value::Int(3)])
        })
        .unwrap();
        let event = head(&home, a);
        let first_pick = pick(&home, b, event);
        // Keep the first change but cancel the second in the picking commit.
        let relay = fork(&home, MAIN);
        home.cherry_pick(
            relay,
            first_pick,
            ReplayActor::System,
            Some(&mut |tx| tx.put(second, super::SCORE, vec![Value::Int(0)])),
        )
        .unwrap();
        let home = reopen(home);
        pick(&home, MAIN, head(&home, relay));
        assert_eq!((total(&home, first), total(&home, second)), (5, 0));
        let home = reopen(home);
        merge(&home, MAIN, a, second, 3);
        assert_eq!(total(&home, first), 5);
    });
}

#[test]
fn a_picked_merge_keeps_its_own_edit_when_the_second_parent_is_already_present() {
    histories(|home, reopen| {
        let (row, a) = start(&home, 10);
        let b = fork(&home, MAIN);
        let event = set(&home, a, row, 13);
        set(&home, b, row, 12);
        home.merge_branch(
            b,
            a,
            &MergeOptions::default(),
            Some(&mut |tx| tx.put(row, super::SCORE, vec![Value::Int(17)])),
        )
        .unwrap();
        pick(&home, MAIN, event);
        let home = reopen(home);
        pick(&home, MAIN, head(&home, b));
        assert_eq!(total(&home, row), 15);
        merge(&reopen(home), MAIN, b, row, 17);
    });
}

mod restored_entities;
mod unchanged_totals;
