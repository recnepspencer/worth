//! S17: records a revert or a pick creates, and the identity each is given.
use worth_query_host::facade::branches::{
    CherryPickOptions, CherryPickParent, ConflictKind, ConflictSubject, RecordChange,
    SemanticChange,
};

use super::patching::Made;
use super::*;

fn stock(title: &str) -> Edit {
    Edit::Stock {
        title: title.to_owned(),
        on_hand: 5,
    }
}

/// The identity of the one record a commit added, or of the one it removed.
fn identity(room: &Stockroom, made: &Made, change: RecordChange) -> String {
    let session = room.session().on_branch(room.called(made.on));
    let head = RefSpec::Branch(named("marker"));
    let diff = session
        .branches()
        .diff(&head, &made.commit)
        .expect("a diff");
    let found = diff.changes().iter().find_map(|one| match one {
        SemanticChange::Entity {
            entity,
            change: found,
            ..
        } if *found == change => entity.identity(),
        _ => None,
    });
    format!("{:?}", found.expect("the commit changed one record"))
}

/// A removed record comes back with its values and its edges, as a record of its
/// own: the identity it had is retired here, and no branch is given it back.
#[test]
fn a_reverted_removal_restores_the_record_under_a_new_identity() {
    on_each_medium("restored", |room| {
        room.edit(room.main(), "bolt", Edit::Receive(3));
        room.edit(room.main(), "bolt", Edit::Pin("cold".to_owned(), 4));
        room.cut(room.main(), "marker");
        room.edit(room.main(), "bolt", Edit::Unlabel("heavy".to_owned()));
        room.edit(room.main(), "bolt", Edit::Unpin("cold".to_owned()));
        room.edit(room.main(), "bolt", Edit::Label("fragile".to_owned()));
        room.edit(room.main(), "bolt", Edit::Unlabel("fragile".to_owned()));
        let made = room.commit("main", "bolt", Edit::Discard);
        assert!(room.item(room.main(), "bolt").is_none());
        let retired = identity(&room, &made, RecordChange::Removed);
        let room = room.reopened();
        let revert = room.reverted("main", &made);
        let room = room.reopened();
        let bolt = room.item(room.main(), "bolt").expect("the item is back");
        assert_eq!((bolt.title.as_str(), bolt.on_hand), ("bolt", 103));
        let restored = identity(&room, &revert, RecordChange::Added);
        assert_ne!(restored, retired, "a retired identity stays retired");

        room.edit(room.main(), "bolt", Edit::Receive(1));
        room.edit(room.main(), "bolt", Edit::Receive(-1));
        room.reverted("main", &revert);
        assert!(room.item(room.main(), "bolt").is_none(), "removed again");
    });
}

/// Edges a commit cut with their record join the record that replaces it.
#[test]
fn edges_removed_with_a_record_are_restored_onto_its_replacement() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        let side = room.branch("side");
        room.edit(side, "bolt", Edit::Unlabel("heavy".to_owned()));
        room.edit(side, "bolt", Edit::Discard);
        room.merged(room.main(), side);
        let merge = room.kept_head("main");
        assert!(room.item(room.main(), "bolt").is_none());
        let undone = room.revert("main", &merge, CherryPickParent::Mainline(0));
        room.applied("main", undone);
        assert_eq!(room.on_hand(room.main(), "bolt"), 100);
        assert_eq!(room.labels(room.main(), "bolt"), ["heavy"]);
        room.edit(room.main(), "bolt", Edit::Unlabel("heavy".to_owned()));
        assert!(room.labels(room.main(), "bolt").is_empty());
    });
}

#[test]
fn a_reverted_birth_removes_the_record_unless_it_changed_since() {
    in_memory(|room| {
        let kept = room.commit("main", "washer", stock("washer"));
        let made = room.commit("main", "rivet", stock("rivet"));
        room.edit(room.main(), "washer", Edit::Receive(1));
        room.reverted("main", &made);
        assert!(room.item(room.main(), "rivet").is_none());
        let conflicts = room.patch_conflicts("main", |room| {
            room.revert("main", &kept, CherryPickParent::Single)
        });
        let [conflict] = conflicts.as_slice() else {
            panic!("only the washer conflicts: {conflicts:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::ModifyDelete);
        assert!(matches!(
            conflict.subject(),
            ConflictSubject::EntityLifecycle { .. }
        ));
        assert_eq!(room.on_hand(room.main(), "washer"), 6);
    });
}

/// A picked birth is the record the other branch has, so they merge as one.
#[test]
fn a_picked_birth_is_the_record_it_was_picked_from() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        let made = room.commit("side", "washer", stock("washer"));
        room.picked("main", &made);
        assert_eq!(room.on_hand(room.main(), "washer"), 5);
        room.edit(room.main(), "washer", Edit::Receive(1));
        room.edit(room.branch("side"), "washer", Edit::Receive(10));
        room.merged(room.main(), room.branch("side"));
        assert_eq!(room.on_hand(room.main(), "washer"), 16);
    });
}

/// A branch that picked a record and removed it is not given it back by a merge,
/// and is told where the other branch changed it.
#[test]
fn a_picked_record_removed_since_stays_removed() {
    in_memory(|room| {
        room.cut(room.main(), "side");
        let made = room.commit("side", "washer", stock("washer"));
        room.picked("main", &made);
        room.edit(room.main(), "washer", Edit::Discard);
        room.edit(room.branch("side"), "nut", Edit::Receive(1));
        room.merged(room.main(), room.branch("side"));
        assert!(room.item(room.main(), "washer").is_none());

        room.edit(room.branch("side"), "washer", Edit::Receive(1));
        let conflicts = room.conflicts(room.main(), room.branch("side"));
        assert_eq!(conflicts[0].kind(), ConflictKind::DeleteModify);
    });
}

/// Picked again after it was removed, a record takes an identity of its own.
#[test]
fn a_birth_picked_again_after_its_removal_takes_a_new_identity() {
    on_each_medium("repicked-birth", |room| {
        room.cut(room.main(), "marker");
        room.cut(room.main(), "side");
        let made = room.commit("side", "washer", stock("washer"));
        let first = room.picked("main", &made);
        room.edit(room.main(), "washer", Edit::Discard);
        let room = room.reopened();
        let redundant = CherryPickOptions::default().allow_redundant_pick();
        let again = room.pick("main", &made, CherryPickParent::Single, redundant);
        let again = room.applied("main", again);
        let room = room.reopened();
        assert_eq!(room.on_hand(room.main(), "washer"), 5);
        assert_ne!(
            identity(&room, &first, RecordChange::Added),
            identity(&room, &again, RecordChange::Added)
        );
    });
}

/// An edge that is no set's member comes back too, and its revert removes it.
#[test]
fn a_reverted_cut_of_a_plain_edge_joins_its_ends_again() {
    in_memory(|room| {
        room.edit(room.main(), "nut", Edit::Pin("cold".to_owned(), 3));
        let made = room.commit("main", "nut", Edit::Unpin("cold".to_owned()));
        assert!(room.pins(room.main(), "nut").is_empty());
        let revert = room.reverted("main", &made);
        assert_eq!(room.pins(room.main(), "nut"), ["cold"]);
        room.reverted("main", &revert);
        assert!(room.pins(room.main(), "nut").is_empty());
    });
}

/// An edge added since needs both its ends, so a revert takes neither silently.
#[test]
fn a_reverted_birth_that_would_cut_a_later_edge_conflicts() {
    in_memory(|room| {
        let made = room.commit("main", "washer", stock("washer"));
        room.edit(room.main(), "washer", Edit::Label("cold".to_owned()));
        let conflicts = room.patch_conflicts("main", |room| {
            room.revert("main", &made, CherryPickParent::Single)
        });
        let [conflict] = conflicts.as_slice() else {
            panic!("only the edge conflicts: {conflicts:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::EndpointRetired);
        assert_eq!(room.labels(room.main(), "washer"), ["cold"]);
    });
}
