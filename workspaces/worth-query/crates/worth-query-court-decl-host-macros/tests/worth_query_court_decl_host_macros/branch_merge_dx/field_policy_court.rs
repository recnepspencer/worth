//! What each column policy makes of two branches' values.
use worth_query_host::facade::branches::{
    ConflictKind, ConflictSubject, MergeDenial, ViolatedRule,
};

use super::*;

fn title(title: &str) -> Edit {
    Edit::Retitle(title.to_owned())
}

#[test]
fn a_change_one_side_made_is_kept_and_both_sides_changes_of_other_fields_combine() {
    on_each_medium("one-sided", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "bolt", title("hex bolt"));
        room.edit(main, "bolt", Edit::Reshelve("B2".to_owned()));
        room.edit(main, "nut", title("wing nut"));
        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        room.merged(main, side);

        let room = room.reopened();
        let bolt = room.item(room.main(), "bolt").unwrap();
        assert_eq!(
            (bolt.title.as_str(), bolt.shelf.as_str()),
            ("hex bolt", "B2")
        );
        assert_eq!(room.item(room.main(), "nut").unwrap().title, "wing nut");
        let side = room.branch("side");
        let untouched = room.item(side, "bolt").unwrap();
        assert_eq!(untouched.shelf, "A1", "the merged branch does not move");
    });
}

/// M2 and the default: no value is taken when both sides changed it, and no
/// conflict is raised when both made the same change.
#[test]
fn a_field_both_sides_changed_conflicts_unless_they_agree() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        for branch in [main, side] {
            room.edit(branch, "nut", title("wing nut"));
        }
        room.edit(main, "bolt", title("long bolt"));
        room.edit(side, "bolt", title("hex bolt"));
        let conflicts = room.conflicts(main, side);
        let [conflict] = conflicts.as_slice() else {
            panic!("only the bolt conflicts: {conflicts:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::BothModified);
        assert!(!conflict.bases_disagree(), "there is one base");
        let ConflictSubject::Field { entity, column } = conflict.subject() else {
            panic!("a field conflicts: {conflict:?}");
        };
        assert_eq!((entity.kind(), column.field()), (Some("Item"), "Title"));
        assert_eq!(
            column.aspect_path(),
            Some("branch_merge_dx.branch_merge_dx.Item.ItemFacts")
        );
        assert_eq!(
            column.aspect(),
            column.locator().aspect().aspect_key().as_str()
        );
        assert_eq!(room.item(main, "bolt").unwrap().title, "long bolt");

        room.edit(side, "bolt", title("long bolt"));
        room.merged(main, side);
        assert_eq!(room.item(main, "nut").unwrap().title, "wing nut");
    });
}

/// S6, M1: both sides took twenty, so forty are gone. Equal values are not one
/// change, and equal request keys on two branches are not one request.
#[test]
fn a_counter_sums_both_sides_even_when_their_values_are_equal() {
    on_each_medium("counter-sum", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        for branch in [main, side] {
            room.edit(branch, "bolt", Edit::Receive(-20));
            room.edit_with_key(branch, "nut", Edit::Receive(1), 1 << 40);
        }
        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        room.merged(main, side);
        assert_eq!(room.on_hand(main, "bolt"), 60);
        assert_eq!(room.on_hand(main, "nut"), 102);

        room.merged(side, main);
        assert_eq!(room.on_hand(side, "bolt"), 60, "each event counts once");
        room.edit(side, "bolt", Edit::Receive(5));
        room.merged(main, side);
        let room = room.reopened();
        assert_eq!(room.on_hand(room.main(), "bolt"), 65);
    });
}

/// S6: the sum is exact, and the rules judge the sum.
#[test]
fn a_counter_that_merges_below_its_rule_is_a_conflict_and_not_a_clamp() {
    on_each_medium("a-counter-that-merges-below-its-rule-is-a-confli", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        for branch in [main, side] {
            room.edit(branch, "bolt", Edit::Receive(-80));
        }
        let conflicts = room.conflicts(main, side);
        let [conflict] = conflicts.as_slice() else {
            panic!("one rule is violated: {conflicts:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::PostMergeInvariant);
        assert!(matches!(
            conflict.subject(),
            ConflictSubject::Invariant {
                rule: ViolatedRule::Declared(_)
            }
        ));
        assert_eq!(room.on_hand(main, "bolt"), 20);
    });
}

#[test]
fn a_declared_comparator_chooses_between_two_changed_values() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        let note = |text: &str| Edit::Note(text.to_owned());
        room.edit(main, "bolt", note("short"));
        room.edit(side, "bolt", note("much longer"));
        room.edit(main, "nut", note("same length"));
        room.edit(side, "nut", note("length same"));
        let conflicts = room.conflicts(main, side);
        assert_eq!(
            conflicts.len(),
            1,
            "only the nut is undecided: {conflicts:?}"
        );
        room.edit(side, "nut", note("the longest of all"));
        room.merged(main, side);
        assert_eq!(room.item(main, "bolt").unwrap().notes, "much longer");
        assert_eq!(room.item(main, "nut").unwrap().notes, "the longest of all");
    });
}

/// Retirement folds the commits it removes into the one that stays, and a
/// counter's events with them. Nothing is lost between.
#[test]
fn a_counter_keeps_every_unit_of_a_history_that_was_retired_and_reopened() {
    on_each_medium("counter-retired", |room| {
        let main = room.main();
        room.cut(main, "side");
        let mut room = room;
        for _ in 0..3 {
            let (main, side) = (room.main(), room.branch("side"));
            for amount in [-7, 3, -1] {
                room.edit(main, "bolt", Edit::Receive(amount));
                room.edit(side, "bolt", Edit::Receive(2 * amount));
            }
            room = room.reopened();
        }
        let (main, side) = (room.main(), room.branch("side"));
        assert_eq!(
            (room.on_hand(main, "bolt"), room.on_hand(side, "bolt")),
            (85, 70)
        );
        room.merged(main, side);
        assert_eq!(room.on_hand(main, "bolt"), 55);
    });
}

/// A merge authors nothing, so retirement may not fold its mainline's events
/// into it.
#[test]
fn a_counter_keeps_the_events_behind_an_earlier_merge() {
    on_each_medium("counter-behind-merge", |room| {
        let main = room.main();
        let (first, _) = (room.cut(main, "first"), room.cut(main, "second"));
        room.edit(main, "bolt", Edit::Receive(-20));
        room.edit(first, "bolt", Edit::Receive(-5));
        room.merged(main, first);
        for shelf in ["B1", "B2", "B3"] {
            room.edit(main, "nut", Edit::Reshelve(shelf.to_owned()));
        }
        let room = room.reopened();
        let (main, second) = (room.main(), room.branch("second"));
        room.edit(second, "bolt", Edit::Receive(-3));
        room.merged(main, second);
        assert_eq!(room.on_hand(main, "bolt"), 72);
    });
}

/// The merged count meets its column's range whole, and is refused outside it.
#[test]
fn a_count_beyond_its_column_is_refused() {
    let room = Stockroom::open(None, 0);
    let (main, side) = (room.main(), room.cut(room.main(), "side"));
    for branch in [main, side] {
        room.edit(branch, "bolt", Edit::Receive(i64::MAX - 100));
    }
    for refused in [
        room.merge(main, side).map(drop),
        room.preview(main, side).map(drop),
    ] {
        let Err(BranchDenial::Merge(MergeDenial::CounterOverflow { field })) = refused else {
            panic!("the sum does not fit: {refused:?}");
        };
        assert_eq!(field, "OnHand");
    }
    assert_eq!(room.on_hand(main, "bolt"), i64::MAX);
}
