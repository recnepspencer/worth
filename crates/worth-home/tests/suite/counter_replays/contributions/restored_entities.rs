//! A modify/delete resolution can restore the entire entity from one
//! branch, overriding earlier choices for individual counter fields.

use super::super::super::fixture::unbounded_work;
use super::super::{labelled, SCORE};
use super::{
    fork, histories, merge, merge_with_choice, pick, set, start, total, BranchId, CommitId,
    EntityId, Home, Resolutions, Side, Value, MAIN, NOTE,
};

/// Choosing the source note restores the whole entity, including the score.
fn restore_from_note(home: &Home, source: BranchId, row: EntityId, mut choices: Resolutions) {
    home.act(source, |tx| tx.put(row, NOTE, vec![Value::text("keep")]))
        .unwrap();
    home.act(MAIN, |tx| tx.delete(row)).unwrap();
    let preview = home
        .preview_merge(MAIN, source, &choices, &unbounded_work())
        .unwrap();
    assert!(preview.conflicts.iter().any(|conflict| {
        conflict.entity() == row
            && conflict.aspect() == NOTE
            && conflict.kind() == super::ConflictKind::ModifyDelete
    }));
    choices.choose_aspect(row, NOTE, Side::Source);
    merge_with_choice(home, source, choices);
}

fn restore_without_pick(home: &Home) -> (EntityId, BranchId, CommitId) {
    let (row, other) = start(home, 10);
    let source = fork(home, MAIN);
    let increment = set(home, other, row, 13);
    pick(home, MAIN, increment);
    assert_eq!(total(home, row), 13);
    restore_from_note(home, source, row, Resolutions::new());
    assert_eq!(total(home, row), 10);
    (row, other, increment)
}

#[test]
fn restoring_a_deleted_entity_releases_target_only_picks_for_a_later_merge() {
    histories(|home, reopen| {
        let (row, other, _) = restore_without_pick(&home);
        merge(&reopen(home), MAIN, other, row, 13);
    });
}

#[test]
fn restoring_a_deleted_entity_releases_target_only_picks_for_replay() {
    histories(|home, reopen| {
        let (row, _, increment) = restore_without_pick(&home);
        let home = reopen(home);
        pick(&home, MAIN, increment);
        assert_eq!(total(&home, row), 13);
    });
}

#[test]
fn restoring_a_deleted_entity_keeps_source_events_despite_a_target_field_choice() {
    histories(|home, reopen| {
        let (row, source) = start(&home, 10);
        let plus = set(&home, source, row, 15);
        let mut choices = Resolutions::new();
        choices.choose_aspect(row, SCORE, Side::Target);
        restore_from_note(&home, source, row, choices);
        let home = reopen(home);
        assert_eq!(total(&home, row), 15);
        pick(&home, MAIN, plus);
        assert_eq!(total(&home, row), 15);
    });
}

#[test]
fn restoring_a_deleted_entity_with_equal_increments_preserves_only_the_keepers_origin() {
    for (keeper, deleted) in [(Side::Source, Side::Target), (Side::Target, Side::Source)] {
        histories(|home, reopen| {
            let row = labelled(&home, "count", 1);
            set(&home, MAIN, row, 10);
            let note = |branch, text| {
                home.act(branch, |tx| tx.put(row, NOTE, vec![Value::text(text)]))
                    .unwrap()
            };
            note(MAIN, "before");
            let source = fork(&home, MAIN);
            let (keep, remove) = if keeper == Side::Source {
                (source, MAIN)
            } else {
                (MAIN, source)
            };
            let retained = set(&home, keep, row, 13);
            let withdrawn = set(&home, remove, row, 13);
            note(keep, "after");
            home.act(remove, |tx| tx.delete(row)).unwrap();
            let mut choices = Resolutions::new();
            choices
                .choose_aspect(row, SCORE, deleted)
                .choose_aspect(row, NOTE, keeper);
            merge_with_choice(&home, source, choices);
            let home = reopen(home);
            assert_eq!(total(&home, row), 13);
            pick(&home, MAIN, retained);
            assert_eq!(total(&home, row), 13);
            pick(&home, MAIN, withdrawn);
            assert_eq!(total(&home, row), 16);
        });
    }
}
