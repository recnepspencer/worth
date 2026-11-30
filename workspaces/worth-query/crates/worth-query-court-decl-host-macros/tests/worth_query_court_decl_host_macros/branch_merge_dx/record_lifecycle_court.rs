//! Records one side created, removed or created again.
use worth_query_host::facade::branches::{ConflictKind, ConflictSubject};

use super::*;

fn stock(title: &str) -> Edit {
    Edit::Stock {
        title: title.to_owned(),
        on_hand: 5,
    }
}

/// A merged record is one record on both branches, so later edits of it merge.
#[test]
fn a_record_carried_by_a_merge_stays_the_same_record() {
    on_each_medium("carried", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "washer", stock("washer"));
        room.edit(side, "washer", Edit::Label("cold".to_owned()));
        room.edit(main, "bolt", Edit::Retitle("long bolt".to_owned()));
        room.merged(main, side);
        assert_eq!(room.on_hand(main, "washer"), 5);
        assert_eq!(room.labels(main, "washer"), ["cold"]);

        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        room.edit(main, "washer", Edit::Receive(-2));
        room.edit(side, "washer", Edit::Receive(-2));
        room.edit(side, "washer", Edit::Unlabel("cold".to_owned()));
        room.edit(main, "gasket", stock("gasket"));
        room.merged(main, side);
        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        assert_eq!(room.on_hand(main, "washer"), 1, "one item, both its counts");
        assert!(room.labels(main, "washer").is_empty());
        room.merged(side, main);
        assert_eq!(room.item(side, "washer"), room.item(main, "washer"));
        assert_eq!(room.item(side, "gasket"), room.item(main, "gasket"));
    });
}

/// S2: two records born apart are one only by their whole unique key.
#[test]
fn records_created_apart_under_one_key_are_one_record() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        for branch in [main, side] {
            room.edit(branch, "washer", stock("washer"));
            room.edit(branch, "washer", Edit::Label("cold".to_owned()));
        }
        room.edit(main, "gasket", stock("gasket"));
        room.edit(side, "rivet", stock("rivet"));
        room.edit(side, "rivet", Edit::Pin("cold".to_owned()));
        room.merged(main, side);
        for sku in ["washer", "gasket", "rivet"] {
            assert!(room.item(main, sku).is_some(), "{sku}");
        }
        assert_eq!(room.labels(main, "washer"), ["cold"]);
        assert_eq!(room.pins(main, "rivet"), ["cold"]);
        assert_eq!(
            room.on_hand(main, "washer"),
            10,
            "each side counted its own in"
        );
    });
}

#[test]
fn records_created_apart_with_different_content_conflict() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(main, "washer", stock("flat washer"));
        room.edit(side, "washer", stock("lock washer"));
        let conflicts = room.conflicts(main, side);
        let [conflict] = conflicts.as_slice() else {
            panic!("only the title conflicts: {conflicts:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::CreateCreateIdentity);
        assert!(matches!(conflict.subject(), ConflictSubject::Field { .. }));
    });
}

#[test]
fn a_removal_of_what_the_other_side_left_alone_is_made() {
    on_each_medium("removed", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "bolt", Edit::Discard);
        room.edit(main, "nut", Edit::Retitle("wing nut".to_owned()));
        room.merged(main, side);
        let room = room.reopened();
        assert!(room.item(room.main(), "bolt").is_none());
        assert_eq!(room.item(room.main(), "nut").unwrap().title, "wing nut");
    });
}

#[test]
fn a_removal_of_what_the_other_side_changed_conflicts() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "bolt", Edit::Discard);
        room.edit(main, "bolt", Edit::Retitle("long bolt".to_owned()));
        for (into, from, expected) in [
            (main, side, ConflictKind::ModifyDelete),
            (side, main, ConflictKind::DeleteModify),
        ] {
            let conflicts = room.conflicts(into, from);
            let [conflict] = conflicts.as_slice() else {
                panic!("the bolt conflicts: {conflicts:?}");
            };
            assert_eq!(conflict.kind(), expected);
            let ConflictSubject::EntityLifecycle { entity } = conflict.subject() else {
                panic!("the item itself conflicts: {conflict:?}");
            };
            assert_eq!(entity.kind(), "Item");
        }
    });
}

#[test]
fn an_edge_to_a_record_the_other_side_removed_conflicts() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "nut", Edit::Discard);
        room.edit(main, "nut", Edit::Pin("cold".to_owned()));
        for (into, from) in [(main, side), (side, main)] {
            let conflicts = room.conflicts(into, from);
            let [conflict] = conflicts.as_slice() else {
                panic!("the edge conflicts: {conflicts:?}");
            };
            assert_eq!(conflict.kind(), ConflictKind::EndpointRetired);
            let ConflictSubject::Relation { kind, .. } = conflict.subject() else {
                panic!("an edge conflicts: {conflict:?}");
            };
            assert_eq!(kind, "Pinned");
        }
    });
}
