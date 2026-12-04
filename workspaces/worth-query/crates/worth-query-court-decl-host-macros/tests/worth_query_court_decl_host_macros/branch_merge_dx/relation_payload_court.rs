//! Field policy, review resolution and directed patches on the same durable edge.
use worth_foundational::facade::AspectValue;
use worth_query_host::facade::branches::{ConflictKind, ConflictSubject, SemanticChange};

use super::reviewing::{conflicted, digest, key, propose};
use super::*;
use worth_query_host::facade::primary_graph::WorthQueryInvariantRelation;

type PinEdge = WorthQueryInvariantRelation<StockSchema, Pinned, Item, Label>;

/// An edit under this key keeps the edge its decision read; one under
/// `CARRY_FOREIGN` writes the kept edge instead of its own.
const KEEP_EDGE: u64 = u64::MAX - 1;
const CARRY_FOREIGN: u64 = u64::MAX - 2;
static KEPT_EDGE: std::sync::Mutex<Option<PinEdge>> = std::sync::Mutex::new(None);

/// The edge a caption edit writes: its own decision's, unless a court carries
/// one kept from another Home's decision.
pub(super) fn edge_to_write(input: &EditStock, decided: Option<&PinEdge>) -> PinEdge {
    let decided = decided.expect("a caption edit decides its pin").clone();
    let mut kept = KEPT_EDGE.lock().unwrap();
    match input.by {
        KEEP_EDGE => *kept = Some(decided.clone()),
        CARRY_FOREIGN => return kept.clone().expect("a kept edge"),
        _ => {}
    }
    decided
}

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
        let mut open = open;
        let Some(worth_query_host::facade::branches::MergeConflict::Relation(conflict)) =
            open.next_unresolved(&session).unwrap()
        else {
            panic!("a typed edge payload conflict");
        };
        open.resolve_relation(
            &session,
            conflict,
            worth_query_host::facade::branches::RelationResolution::KeepSource,
        )
        .unwrap();
        let proposal = open.seal_and_submit(&session).unwrap();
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

/// Two Homes of one program number their records alike, so an edge another
/// Home's decision read can name the very ids this decision read. It still
/// opens no door: only the decision's own projection issues writable edges.
#[test]
fn an_edge_another_homes_decision_read_is_refused_even_when_its_ids_collide() {
    let foreign = Stockroom::open(None, 0);
    pin(&foreign);
    let main = foreign.main();
    foreign.edit_with_key(
        main,
        "bolt",
        Edit::PinCaption("heavy".into(), "kept".into()),
        KEEP_EDGE,
    );

    in_memory(|room| {
        pin(&room);
        let main = room.main();
        let edit = Edit::PinCaption("heavy".into(), "carried".into());
        let refused = room
            .session()
            .on_branch(main)
            .run_with_key(
                EditStock {
                    sku: "bolt".into(),
                    by: CARRY_FOREIGN,
                    edit,
                },
                &CARRY_FOREIGN,
            )
            .expect_err("a foreign edge is refused");
        let shown = format!("{refused:?}");
        assert!(shown.contains("ForeignEffectTarget"), "{shown}");
        assert_eq!(read(&room, main), (5, String::new()), "nothing was written");
    });
    let kept = KEPT_EDGE
        .lock()
        .unwrap()
        .clone()
        .expect("the foreign edge was kept");
    drop(foreign);
    let room = Stockroom::open(None, 0);
    pin(&room);
    room.edit_with_key(
        room.main(),
        "bolt",
        Edit::PinCaption("heavy".into(), "own".into()),
        KEEP_EDGE,
    );
    let own = KEPT_EDGE
        .lock()
        .unwrap()
        .clone()
        .expect("this Home's edge was kept");
    assert_eq!(
        (own.from().entity_id(), own.to().entity_id()),
        (kept.from().entity_id(), kept.to().entity_id()),
        "the two Homes' edges collide"
    );
}

#[test]
fn a_portable_review_replays_updates_to_existing_relation_payloads() {
    in_memory(|room| {
        pin(&room);
        let main = room.main();
        let side = room.cut(main, "edge-source");
        room.edit(side, "bolt", Edit::PinWeight("heavy".into(), 9));
        room.edit(
            side,
            "bolt",
            Edit::PinCaption("heavy".into(), "archived".into()),
        );
        let proposal = super::reviewing::proposed(propose(&room, main, side, "edge archive"));
        let archive = room
            .session()
            .branches()
            .export_review_archive(proposal.id())
            .unwrap();
        proposal
            .cancel(&room.session())
            .map_err(|(_, denial)| denial)
            .unwrap();
        room.session()
            .branches()
            .delete_branch(&named("edge-source"))
            .unwrap();

        super::review_archive_court::approve_imported(&room, &archive);
        assert_eq!(read(&room, main), (9, "archived".into()));
    });
}
