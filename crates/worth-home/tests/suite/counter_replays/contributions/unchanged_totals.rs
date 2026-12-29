//! Equal row values can carry different sets of counter changes.

use super::super::super::fixture::unbounded_work;
use super::super::super::fixture::{NODE, SCOPE};
use super::super::{labelled, SCORE};
use super::{
    fork, head, histories, merge, merge_with_choice, pick, set, start, total, CommitId, EntityId,
    Home, Resolutions, Side, Value, MAIN, NOTE,
};
use worth_home::ReplayActor;
use worth_id::ScopeKey;
use worth_relational::{cluster_of, ConflictReason, Error};

/// Two different edits cancel numerically. The note also makes the join
/// observable to a replay that looks only at changed values.
fn balanced_join(home: &Home, note: Option<&str>) -> (EntityId, CommitId, CommitId) {
    let (row, _) = home
        .act(MAIN, |tx| tx.create(NODE, cluster_of(SCOPE), SCOPE))
        .unwrap();
    set(home, MAIN, row, 0);
    let source = fork(home, MAIN);
    labelled(home, "independent", 2);
    let branch = fork(home, MAIN);
    let plus = set(home, source, row, 5);
    set(home, source, row, 0);
    if let Some(text) = note {
        home.act(source, |tx| tx.put(row, NOTE, vec![Value::text(text)]))
            .unwrap();
    }
    merge(home, branch, source, row, 0);
    (row, plus, head(home, branch))
}

#[test]
fn reverting_a_balanced_pick_frees_both_origins() {
    histories(|home, reopen| {
        let (row, plus, joined) = balanced_join(&home, Some("joined"));
        let picked = pick(&home, MAIN, joined);
        assert_eq!(total(&home, row), 0);
        let home = reopen(home);
        home.revert_commit(MAIN, picked, ReplayActor::System, None)
            .unwrap();
        let home = reopen(home);
        pick(&home, MAIN, plus);
        assert_eq!(total(&home, row), 5);
    });
}

#[test]
fn reapplying_a_join_that_kept_the_target_preserves_a_later_revert() {
    histories(|home, reopen| {
        let (row, source) = start(&home, 0);
        let plus = set(&home, source, row, 5);
        let picked = pick(&home, MAIN, plus);
        merge(&home, MAIN, source, row, 5);
        let joined = head(&home, MAIN);
        home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
        home.revert_commit(MAIN, picked, ReplayActor::System, None)
            .unwrap();
        let home = reopen(home);
        home.reapply_undone_merge(MAIN, joined, ReplayActor::System, None)
            .unwrap();
        assert_eq!(total(&home, row), 0);
        let home = reopen(home);
        pick(&home, MAIN, plus);
        assert_eq!(total(&home, row), 5);
    });
}

#[test]
fn a_balanced_pick_fences_a_concurrent_pick_of_one_of_its_origins() {
    histories(|home, reopen| {
        let (row, plus, joined) = balanced_join(&home, Some("joined"));
        let home = reopen(home);
        let raced = home.cherry_pick(
            MAIN,
            plus,
            ReplayActor::System,
            Some(&mut |_| {
                home.cherry_pick(MAIN, joined, ReplayActor::System, None)?;
                Ok(())
            }),
        );
        assert!(
            matches!(
                raced,
                Err(Error::Conflict(
                    ConflictReason::ReadSetChanged | ConflictReason::WriteWrite
                ))
            ),
            "{raced:?}"
        );
        assert_eq!(total(&home, row), 0);
        pick(&home, MAIN, plus);
        assert_eq!(total(&home, row), 0);
    });
}

#[test]
fn a_choice_for_a_vanished_conflict_does_not_replace_the_incoming_origin() {
    histories(|home, reopen| {
        let (row, source) = start(&home, 10);
        let plus = set(&home, source, row, 15);
        set(&home, MAIN, row, 100);
        let mut choices = Resolutions::new();
        let preview = home
            .preview_merge(MAIN, source, &choices, &unbounded_work())
            .unwrap();
        assert_eq!(preview.conflicts.len(), 1);
        choices.choose(&preview.conflicts[0], Side::Target);
        set(&home, MAIN, row, 10);
        merge_with_choice(&home, source, choices);
        assert_eq!(total(&home, row), 15);
        let home = reopen(home);
        pick(&home, MAIN, plus);
        assert_eq!(total(&home, row), 15);
    });
}

#[test]
fn an_unused_target_choice_preserves_the_origin_shared_with_a_relay() {
    histories(|home, reopen| {
        let (row, source) = start(&home, 0);
        let relay = fork(&home, MAIN);
        let plus = set(&home, source, row, 5);
        pick(&home, relay, plus);
        labelled(&home, "independent", 2);
        let mut choices = Resolutions::new();
        choices.choose_aspect(row, SCORE, Side::Target);
        merge_with_choice(&home, source, choices);
        assert_eq!(total(&home, row), 5);
        merge(&reopen(home), MAIN, relay, row, 5);
    });
}

#[test]
fn a_pick_with_only_balanced_counter_events_makes_a_replayable_commit() {
    histories(|home, reopen| {
        let (row, plus, joined) = balanced_join(&home, None);
        let prior = head(&home, MAIN);
        let picked = pick(&home, MAIN, joined);
        assert_ne!(prior, picked);
        let home = reopen(home);
        pick(&home, MAIN, plus);
        assert_eq!(total(&home, row), 0);
        home.revert_commit(MAIN, picked, ReplayActor::System, None)
            .unwrap();
        pick(&home, MAIN, plus);
        assert_eq!(total(&home, row), 5);
    });
}

#[test]
fn an_unused_source_choice_keeps_the_targets_independent_increment() {
    histories(|home, reopen| {
        let (row, source) = start(&home, 10);
        let plus = set(&home, source, row, 15);
        set(&home, source, row, 10);
        let local = set(&home, MAIN, row, 12);
        let mut choices = Resolutions::new();
        choices.choose_aspect(row, SCORE, Side::Source);
        merge_with_choice(&home, source, choices);
        let home = reopen(home);
        pick(&home, MAIN, plus);
        pick(&home, MAIN, local);
        assert_eq!(total(&home, row), 12);
    });
}

#[test]
fn a_balanced_revert_follows_the_counter_across_clusters() {
    histories(|home, reopen| {
        let (row, plus, joined) = balanced_join(&home, None);
        let picked = pick(&home, MAIN, joined);
        let other = ScopeKey::__from_raw_storage(2);
        assert_ne!(cluster_of(SCOPE), cluster_of(other));
        home.act(MAIN, |tx| tx.move_scope(row, other)).unwrap();
        let home = reopen(home);
        let receipt = home
            .revert_commit(MAIN, picked, ReplayActor::System, None)
            .unwrap();
        assert!(receipt.commit().is_some());
        assert_eq!(
            home.begin(MAIN, None).unwrap().scope_of(row).unwrap(),
            Some(other)
        );
        assert_eq!(total(&home, row), 0);
        home.act(MAIN, |tx| tx.move_scope(row, SCOPE)).unwrap();
        let home = reopen(home);
        pick(&home, MAIN, plus);
        assert_eq!(total(&home, row), 5);
    });
}

fn merge_new_counter(home: &Home) -> (EntityId, super::BranchId, CommitId) {
    let source = fork(home, MAIN);
    let (row, _) = home
        .act(source, |tx| tx.create(NODE, cluster_of(SCOPE), SCOPE))
        .unwrap();
    set(home, source, row, 10);
    let plus = set(home, source, row, 15);
    labelled(home, "independent", 2);
    merge(home, MAIN, source, row, 15);
    (row, source, plus)
}

#[test]
fn a_source_revert_reaches_a_counter_introduced_by_merge() {
    histories(|home, reopen| {
        let (row, source, plus) = merge_new_counter(&home);
        home.revert_commit(source, plus, ReplayActor::System, None)
            .unwrap();
        merge(&reopen(home), MAIN, source, row, 10);
    });
}

#[test]
fn a_counter_introduced_by_merge_already_carries_its_source_increment() {
    histories(|home, reopen| {
        let (row, _, plus) = merge_new_counter(&home);
        let home = reopen(home);
        pick(&home, MAIN, plus);
        assert_eq!(total(&home, row), 15);
    });
}

#[test]
fn restoring_a_deleted_counter_from_source_keeps_its_increment() {
    histories(|home, reopen| {
        let (row, source) = start(&home, 10);
        let plus = set(&home, source, row, 15);
        home.act(MAIN, |tx| tx.remove(row, SCORE)).unwrap();
        let mut choices = Resolutions::new();
        let preview = home
            .preview_merge(MAIN, source, &choices, &unbounded_work())
            .unwrap();
        assert_eq!(preview.conflicts.len(), 1);
        choices.choose(&preview.conflicts[0], Side::Source);
        merge_with_choice(&home, source, choices);
        let home = reopen(home);
        assert_eq!(total(&home, row), 15);
        pick(&home, MAIN, plus);
        assert_eq!(total(&home, row), 15);
        home.revert_commit(source, plus, ReplayActor::System, None)
            .unwrap();
        merge(&reopen(home), MAIN, source, row, 10);
    });
}

#[test]
fn a_balanced_revert_fences_an_edit_at_the_new_placement() {
    histories(|home, reopen| {
        let (row, _, joined) = balanced_join(&home, None);
        let picked = pick(&home, MAIN, joined);
        home.act(MAIN, |tx| {
            tx.move_scope(row, ScopeKey::__from_raw_storage(2))
        })
        .unwrap();
        let home = reopen(home);
        let raced = home.revert_commit(
            MAIN,
            picked,
            ReplayActor::System,
            Some(&mut |_| {
                set(&home, MAIN, row, 7);
                Ok(())
            }),
        );
        assert!(
            matches!(
                raced,
                Err(Error::Conflict(
                    ConflictReason::ReadSetChanged | ConflictReason::WriteWrite
                ))
            ),
            "{raced:?}"
        );
        assert_eq!(total(&home, row), 7);
    });
}

#[test]
fn a_balanced_pick_weighs_the_increment_already_held_at_the_new_placement() {
    histories(|home, reopen| {
        let (row, plus, joined) = balanced_join(&home, None);
        pick(&home, MAIN, plus);
        home.act(MAIN, |tx| {
            tx.move_scope(row, ScopeKey::__from_raw_storage(2))
        })
        .unwrap();
        let home = reopen(home);
        assert_eq!(total(&home, row), 5);
        pick(&home, MAIN, joined);
        assert_eq!(total(&home, row), 0);
    });
}

#[test]
fn a_replayed_value_change_still_conflicts_with_a_cross_cluster_move() {
    histories(|home, reopen| {
        let (row, plus, _) = balanced_join(&home, None);
        home.act(MAIN, |tx| {
            tx.move_scope(row, ScopeKey::__from_raw_storage(2))
        })
        .unwrap();
        let home = reopen(home);
        assert!(matches!(
            home.cherry_pick(MAIN, plus, ReplayActor::System, None),
            Err(Error::MergeConflicts { conflicts: 1 })
        ));
        assert_eq!(total(&home, row), 0);
    });
}
