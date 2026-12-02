//! S17: undoing one commit on a branch that holds it.
use worth_query_host::facade::branches::{
    CherryPickOptions, CherryPickParent, ConflictKind, ConflictSubject, MergeDenial,
};

use super::*;

fn title(title: &str) -> Edit {
    Edit::Retitle(title.to_owned())
}

/// M13: a counter has no inverse triple. `0 -> +1` reverts to 0, the revert
/// reverts to 1, and what came between stays.
#[test]
fn a_counted_change_reverts_and_its_revert_reverts_it_back() {
    on_each_medium("revert-counter", |room| {
        let made = room.commit("main", "bolt", Edit::Adjust(1));
        assert_eq!(room.balance("main", "bolt"), 1);
        let room = room.reopened();
        let revert = room.reverted("main", &made);
        assert_eq!(room.balance("main", "bolt"), 0);
        room.edit(room.main(), "bolt", Edit::Adjust(40));
        let room = room.reopened();
        assert_eq!(room.balance("main", "bolt"), 40);
        let restored = room.reverted("main", &revert);
        let room = room.reopened();
        assert_eq!(room.balance("main", "bolt"), 41);
        room.reverted("main", &restored);
        assert_eq!(room.balance("main", "bolt"), 40);
    });
}

/// The opposite of the least value a column holds is one it cannot hold.
#[test]
fn the_least_value_of_a_column_reverts_exactly() {
    on_each_medium("revert-least", |room| {
        let made = room.commit("main", "bolt", Edit::Adjust(i64::MIN));
        assert_eq!(room.balance("main", "bolt"), i64::MIN);
        let room = room.reopened();
        room.reverted("main", &made);
        let room = room.reopened();
        assert_eq!(room.balance("main", "bolt"), 0);
    });
}

/// Both events stay in history: a branch that merges the change and its revert
/// gets neither, and one that had only the change gets the revert.
#[test]
fn a_reverted_event_and_its_opposite_both_stay_in_history() {
    on_each_medium("revert-merged", |room| {
        room.cut(room.main(), "before");
        let made = room.commit("main", "bolt", Edit::Receive(5));
        room.cut(room.main(), "after");
        room.edit(room.branch("before"), "bolt", Edit::Receive(1));
        room.edit(room.branch("after"), "bolt", Edit::Receive(1));
        room.reverted("main", &made);
        let room = room.reopened();
        for (branch, expected) in [("before", 101), ("after", 101)] {
            room.merged(room.branch(branch), room.main());
            assert_eq!(
                room.on_hand(room.branch(branch), "bolt"),
                expected,
                "{branch}"
            );
        }
    });
}

#[test]
fn a_value_reverts_to_what_it_was_and_other_fields_keep_theirs() {
    on_each_medium("a-value-reverts-to-what-it-was-and-other-fields-", |room| {
        let made = room.commit("main", "bolt", title("hex bolt"));
        room.edit(room.main(), "bolt", Edit::Reshelve("B2".to_owned()));
        room.edit(room.main(), "nut", title("wing nut"));
        room.reverted("main", &made);
        let bolt = room.item(room.main(), "bolt").unwrap();
        assert_eq!((bolt.title.as_str(), bolt.shelf.as_str()), ("bolt", "B2"));
        assert_eq!(room.item(room.main(), "nut").unwrap().title, "wing nut");
    });
}

#[test]
fn a_value_changed_again_since_conflicts_instead_of_being_lost() {
    in_memory(|room| {
        let made = room.commit("main", "bolt", title("hex bolt"));
        room.edit(room.main(), "bolt", title("long bolt"));
        let conflicts = room.patch_conflicts("main", |room| {
            room.revert("main", &made, CherryPickParent::Single)
        });
        let [conflict] = conflicts.as_slice() else {
            panic!("only the title conflicts: {conflicts:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::BothModified);
        assert!(matches!(conflict.subject(), ConflictSubject::Field { .. }));
        assert_eq!(room.item(room.main(), "bolt").unwrap().title, "long bolt");
    });
}

/// The program's rules judge a revert as they judge any commit.
#[test]
fn a_revert_the_rules_do_not_allow_is_a_conflict() {
    on_each_medium("a-revert-the-rules-do-not-allow-is-a-conflict", |room| {
        let made = room.commit("main", "bolt", Edit::Receive(50));
        room.edit(room.main(), "bolt", Edit::Receive(-120));
        let conflicts = room.patch_conflicts("main", |room| {
            room.revert("main", &made, CherryPickParent::Single)
        });
        assert_eq!(conflicts[0].kind(), ConflictKind::PostMergeInvariant);
        assert_eq!(room.on_hand(room.main(), "bolt"), 30);
    });
}

/// Reverting a merge against its mainline undoes what it brought in, and nothing
/// of what it was brought into.
#[test]
fn a_merge_reverts_against_the_parent_named() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        room.edit(room.main(), "bolt", Edit::Receive(1));
        room.edit(room.branch("side"), "bolt", Edit::Receive(20));
        room.edit(room.branch("side"), "nut", title("wing nut"));
        room.merged(room.main(), room.branch("side"));
        let merge = room.kept_head("main");
        room.edit(room.main(), "bolt", Edit::Receive(300));
        let undone = room.revert("main", &merge, CherryPickParent::Mainline(0));
        room.applied("main", undone);
        assert_eq!(room.on_hand(room.main(), "bolt"), 401);
        assert_eq!(room.item(room.main(), "nut").unwrap().title, "nut");
    });
}

#[test]
fn only_a_change_the_branch_holds_and_has_not_undone_is_reverted() {
    on_each_medium("revert-standing", |room| {
        room.cut(room.main(), "side");
        let made = room.commit("side", "bolt", Edit::Receive(5));
        let denial = room.refused("main", |room| {
            room.revert("main", &made, CherryPickParent::Single)
        });
        assert!(matches!(denial, MergeDenial::PatchNotApplied), "{denial:?}");

        room.merged(room.main(), room.branch("side"));
        let room = room.reopened();
        let revert = room.reverted("main", &made);
        assert_eq!(room.on_hand(room.main(), "bolt"), 100);
        let room = room.reopened();
        let denial = room.refused("main", |room| {
            room.revert("main", &made, CherryPickParent::Single)
        });
        assert!(
            matches!(denial, MergeDenial::AlreadyCompensated),
            "{denial:?}"
        );
        room.reverted("main", &revert);
        assert_eq!(room.on_hand(room.main(), "bolt"), 105);
        room.reverted("main", &made);
        assert_eq!(room.on_hand(room.main(), "bolt"), 100);
    });
}

/// What was reverted is picked again as a change of its own: its first events are
/// spent here.
#[test]
fn a_reverted_change_can_be_picked_again() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        let made = room.commit("side", "bolt", Edit::Receive(5));
        let first = room.picked("main", &made);
        room.reverted("main", &first);
        assert_eq!(room.on_hand(room.main(), "bolt"), 100);
        let again = room.picked("main", &made);
        assert_eq!(room.on_hand(room.main(), "bolt"), 105);
        room.merged(room.main(), room.branch("side"));
        assert_eq!(room.on_hand(room.main(), "bolt"), 105, "merged once more");
        room.reverted("main", &again);
        assert_eq!(room.on_hand(room.main(), "bolt"), 100);
    });
}

/// Half a merge cannot be undone whole, or picked whole.
#[test]
fn a_change_undone_in_part_is_neither_reverted_nor_picked() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        let part = room.commit("side", "bolt", Edit::Receive(5));
        room.edit(room.branch("side"), "nut", Edit::Receive(7));
        room.edit(room.main(), "nut", Edit::Receive(1));
        room.merged(room.main(), room.branch("side"));
        let merge = room.kept_head("main");
        room.reverted("main", &part);
        let parent = CherryPickParent::Mainline(0);
        for denial in [
            room.refused("main", |room| room.revert("main", &merge, parent)),
            room.refused("main", |room| {
                room.pick("main", &merge, parent, CherryPickOptions::default())
            }),
        ] {
            assert!(
                matches!(denial, MergeDenial::PartlyCompensated),
                "{denial:?}"
            );
        }
    });
}

#[test]
fn a_revert_of_an_older_revision_is_refused() {
    in_memory(|room| {
        let made = room.commit("main", "bolt", Edit::Receive(5));
        let main = room.main();
        let stale = room.revision(main);
        room.edit(main, "nut", Edit::Receive(1));
        let session = room.session();
        let branches = session.branches();
        let refused = branches.revert_commit(main, stale, &made.commit, CherryPickParent::Single);
        assert!(matches!(refused, Err(BranchDenial::Moved)), "{refused:?}");
        assert_eq!(room.on_hand(main, "bolt"), 105);
    });
}
