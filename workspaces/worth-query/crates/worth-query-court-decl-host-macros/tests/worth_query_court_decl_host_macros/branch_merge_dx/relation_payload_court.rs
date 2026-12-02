//! Field policy, review resolution and directed patches on the same durable edge.
use worth_foundational::facade::AspectValue;
use worth_query_host::facade::branches::{ConflictKind, ConflictSubject, SemanticChange};

use super::reviewing::{conflicted, digest, key, propose, resolved_by_source};
use super::*;

fn pin(room: &Stockroom) {
    room.edit(room.main(), "bolt", Edit::Pin("heavy".into(), 5));
}

fn read(room: &Stockroom, branch: Branch) -> (u64, String) {
    let rows = room
        .session()
        .on_branch(branch)
        .query(ReadPinPayloads { sku: "bolt".into() })
        .unwrap();
    let [row] = rows.as_slice() else {
        panic!("one item with its payload");
    };
    let [pin] = row.pins.as_slice() else {
        panic!("one edge: {:?}", row.pins);
    };
    (pin.weight, pin.caption.clone())
}

#[test]
fn disjoint_and_counter_edits_reconcile_on_one_edge() {
    on_each_medium("edge-disjoint", |room| {
        pin(&room);
        let main = room.main();
        let side = room.cut(main, "side");
        room.edit(
            main,
            "bolt",
            Edit::PinCaption("heavy".into(), "checked".into()),
        );
        room.edit(side, "bolt", Edit::PinWeight("heavy".into(), 8));
        room.merged(main, side);
        assert_eq!(read(&room, main), (8, "checked".into()));

        room.edit(main, "bolt", Edit::PinWeight("heavy".into(), 10));
        room.edit(side, "bolt", Edit::PinWeight("heavy".into(), 9));
        room.merged(main, side);
        let room = room.reopened();
        assert_eq!(read(&room, room.main()), (11, "checked".into()));
    });
}

#[test]
fn a_same_edge_value_conflict_resolves_through_a_durable_review() {
    on_each_medium("edge-conflict", |room| {
        pin(&room);
        let main = room.main();
        let side = room.cut(main, "side");
        room.edit(
            main,
            "bolt",
            Edit::PinCaption("heavy".into(), "target".into()),
        );
        room.edit(
            side,
            "bolt",
            Edit::PinCaption("heavy".into(), "source".into()),
        );
        let conflicts = room.conflicts(main, side);
        let [conflict] = conflicts.as_slice() else {
            panic!("one same-field conflict: {conflicts:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::ValueConflict);
        assert!(
            matches!(conflict.subject(), ConflictSubject::RelationField { relation: Some(_), column, .. } if column.field() == "Caption")
        );

        let id = conflicted(propose(&room, main, side, "edge proposal")).id();
        let room = room.reopened();
        let session = room.session();
        let branches = session.branches();
        let worth_query_host::facade::branches::ResumedReview::Open(open) =
            branches.resume_review(id).unwrap()
        else {
            panic!("the field conflict is still resolvable after reopen");
        };
        let proposal = resolved_by_source(&room, open);
        branches
            .approve_merge(
                room.main(),
                &proposal,
                digest(&room, &proposal),
                room.revision(room.main()),
                key("admit edge"),
            )
            .unwrap();
        assert_eq!(read(&room, room.main()), (5, "source".into()));
    });
}

#[test]
fn pick_and_revert_apply_only_the_edge_fields_of_the_directed_commit() {
    on_each_medium("edge-patches", |room| {
        pin(&room);
        let main = room.main();
        room.cut(main, "source");
        let edited = room.commit(
            "source",
            "bolt",
            Edit::PinCaption("heavy".into(), "picked".into()),
        );
        room.edit(main, "bolt", Edit::PinWeight("heavy".into(), 6));
        let picked = room.picked("main", &edited);
        assert_eq!(read(&room, main), (6, "picked".into()));
        room.reverted("main", &picked);
        let room = room.reopened();
        assert_eq!(read(&room, room.main()), (6, String::new()));
    });
}

#[test]
fn reverting_an_optional_counter_restores_absence_and_keeps_the_caption() {
    on_each_medium("edge-optional-counter", |room| {
        let main = room.main();
        pin(&room);
        let written = room.commit("main", "bolt", Edit::PinTally("heavy".into(), 5));
        let before = room.commit(
            "main",
            "bolt",
            Edit::PinCaption("heavy".into(), "kept".into()),
        );
        let reverted = room.reverted("main", &written);
        let room = room.reopened();
        let delta = room
            .session()
            .branches()
            .diff(&before.commit, &reverted.commit)
            .unwrap();
        assert!(
            matches!(delta.changes(), [SemanticChange::RelationField {
                column, before: Some(AspectValue::UInt64(5)), after: None, ..
            }] if column.field() == "Tally"),
            "{:?}",
            delta.changes()
        );
    });
}

#[test]
fn whole_product_review_binds_the_payload_that_an_added_edge_carries() {
    on_each_medium("edge-review-values", |room| {
        let main = room.main();
        let side = room.cut(main, "side");
        room.edit(side, "bolt", Edit::Pin("heavy".into(), 4));
        room.edit(
            side,
            "bolt",
            Edit::PinCaption("heavy".into(), "reviewed".into()),
        );
        let PreviewOutcome::Preview(preview) = room.preview(main, side).unwrap() else {
            panic!("a new edge changes the target");
        };
        assert!(preview.changes().iter().any(|change| matches!(
            change,
            SemanticChange::RelationField { column, before: None, after: Some(AspectValue::String(text)), .. }
                if column.field() == "Caption" && text.canonical_text() == "reviewed"
        )));
        room.merged(main, side);
        assert_eq!(read(&room, main), (4, "reviewed".into()));
    });
}

/// A Home's runtime identity and its readers' projection identities are minted
/// from separate process-wide counters. Retaining another projection authority
/// first moves one counter alone; an edge payload write still holds, as it does
/// under concurrently opened Homes.
#[test]
fn an_edge_payload_write_does_not_depend_on_the_homes_runtime_identity() {
    in_memory(|skewing| drop(skewing.home.retain_invariant_projection_authority()));
    in_memory(|room| {
        pin(&room);
        let main = room.main();
        room.edit(
            main,
            "bolt",
            Edit::PinCaption("heavy".into(), "skewed".into()),
        );
        room.edit(main, "bolt", Edit::PinTally("heavy".into(), 2));
        assert_eq!(read(&room, main), (5, "skewed".into()));
    });
}
