//! Reviewed merges of branches with more than one common base.
use worth_query_host::facade::branches::{
    AspectValue, ConflictKind, ConflictValues, ResumedReview, SemanticChange,
};

use super::reviewing::*;
use super::*;

fn crossed(room: &Stockroom, main: Branch, side: Branch, cuts: [&str; 2]) {
    let old_main = room.cut(main, cuts[0]);
    let old_side = room.cut(side, cuts[1]);
    room.merged(main, old_side);
    room.merged(side, old_main);
}

fn crossed_edits(room: &Stockroom) -> (Branch, Branch) {
    let main = room.main();
    let side = room.cut(main, "side");
    room.edit(main, "bolt", retitle("long bolt"));
    room.edit(side, "bolt", Edit::Reshelve("B2".to_owned()));
    crossed(room, main, side, ["old-main", "old-side"]);
    (main, side)
}

#[test]
fn disjoint_changes_since_a_criss_cross_land_in_both_directions() {
    on_each_medium("criss-cross-review", |room| {
        let (main, side) = crossed_edits(&room);
        // Restoring a value from before the crossing exposes a false conflict
        // if the two bases are used independently.
        room.edit(main, "bolt", retitle("bolt"));
        room.edit(side, "bolt", Edit::Reshelve("C3".to_owned()));
        room.cut(main, "main-tip");

        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        let session = room.session();
        let branches = session.branches();
        let heads = [RefSpec::Head(main), RefSpec::Head(side)];
        let bases = branches.merge_bases(&heads[0], &heads[1]).unwrap();
        assert_eq!(bases.len(), 2);
        assert_eq!(bases, branches.merge_bases(&heads[1], &heads[0]).unwrap());
        let mut canonical = bases;
        canonical.sort_unstable_by_key(|base| base.ordinal());
        let PreviewOutcome::Preview(preview) = branches
            .preview_merge_with_target_changes(main, side)
            .unwrap()
        else {
            panic!("the crossing is previewed");
        };
        let [SemanticChange::Field {
            column,
            before,
            after,
            ..
        }] = preview.target_changes().unwrap()
        else {
            panic!("only the title changed on the target");
        };
        assert_eq!(column.field(), "Title");
        assert_eq!(
            before.as_ref().and_then(AspectValue::raw_text),
            Some("long bolt")
        );
        assert_eq!(after.as_ref().and_then(AspectValue::raw_text), Some("bolt"));
        for (into, from, request) in [
            (main, side, "forward-review"),
            (side, room.branch("main-tip"), "reverse-review"),
        ] {
            let revision = head(&room, into);
            let proposal = proposed(propose(&room, into, from, request));
            let packet = branches.review_packet(proposal.id()).unwrap();
            assert_eq!(packet.merge_bases(), canonical);
            branches
                .approve_merge(into, &proposal, packet.digest(), revision, key(request))
                .expect("the clean review lands");
            let bolt = room.item(into, "bolt").unwrap();
            assert_eq!(bolt.title, "bolt");
            assert_eq!(bolt.shelf, "C3");
        }
    });
}

#[test]
fn a_conflict_reports_the_synthesized_value_and_resumes_after_reopen() {
    on_each_medium("criss-cross-conflict", |room| {
        let (main, side) = crossed_edits(&room);
        room.edit(main, "bolt", retitle("machine bolt"));
        room.edit(side, "bolt", retitle("stove bolt"));
        let review = conflicted(propose(&room, main, side, "conflicting-review"));
        let id = review.id();
        drop(review);
        let room = room.reopened();
        let preview = room.conflicts(room.main(), room.branch("side"));
        let [conflict] = preview.as_slice() else {
            panic!("one title conflict: {preview:?}");
        };
        assert_eq!(conflict.kind(), ConflictKind::BothModified);
        let Some(ConflictValues::Field(decision)) = conflict.values() else {
            panic!("the conflicting values are disclosed");
        };
        assert_eq!(decision.bases().len(), 1);
        assert_eq!(
            decision.base().and_then(AspectValue::raw_text),
            Some("long bolt")
        );
        assert_eq!(
            decision.target().and_then(AspectValue::raw_text),
            Some("machine bolt")
        );
        assert_eq!(
            decision.source().and_then(AspectValue::raw_text),
            Some("stove bolt")
        );
        let ResumedReview::Open(review) = room.session().branches().resume_review(id).unwrap()
        else {
            panic!("the conflicted review resumes");
        };
        let proposal = resolved_by_source(&room, review);
        let reviewed = digest(&room, &proposal);
        approve(
            &room,
            &proposal,
            reviewed,
            head(&room, room.main()),
            "conflict-approved",
        )
        .unwrap();
        assert_eq!(room.item(room.main(), "bolt").unwrap().title, "stove bolt");
    });
}

#[test]
fn nested_crossings_synthesize_their_own_base_first() {
    on_each_medium("nested-crossing", |room| {
        let (main, side) = crossed_edits(&room);
        room.edit(main, "bolt", retitle("machine bolt"));
        room.edit(side, "bolt", Edit::Reshelve("C3".to_owned()));
        crossed(&room, main, side, ["middle-main", "middle-side"]);
        room.edit(main, "bolt", retitle("long bolt"));
        room.edit(side, "bolt", Edit::Reshelve("B2".to_owned()));

        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        let proposal = proposed(propose(&room, main, side, "nested-review"));
        let reviewed = digest(&room, &proposal);
        approve(
            &room,
            &proposal,
            reviewed,
            head(&room, main),
            "nested-approved",
        )
        .unwrap();
        let bolt = room.item(main, "bolt").unwrap();
        assert_eq!(bolt.title, "long bolt");
        assert_eq!(bolt.shelf, "B2");
    });
}

#[test]
fn a_third_base_compares_with_the_ancestry_of_the_whole_prefix() {
    on_each_medium("three-crossed-bases", |room| {
        let main = room.main();
        let side = room.cut(main, "side");
        room.edit(main, "bolt", retitle("shared bolt"));
        let third = room.cut(main, "third");
        room.edit(main, "bolt", retitle("main bolt"));
        room.edit(side, "nut", retitle("side nut"));
        room.edit(third, "bolt", Edit::Reshelve("B2".to_owned()));
        let old_main = room.cut(main, "old-main");
        let old_side = room.cut(side, "old-side");
        room.merged(main, old_side);
        room.merged(main, third);
        room.merged(side, third);
        room.merged(side, old_main);
        room.edit(main, "bolt", retitle("shared bolt"));
        room.edit(side, "nut", retitle("wing nut"));

        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        let session = room.session();
        let branches = session.branches();
        let bases = branches
            .merge_bases(&RefSpec::Head(main), &RefSpec::Head(side))
            .unwrap();
        assert_eq!(bases.len(), 3);
        let proposal = proposed(propose(&room, main, side, "three-bases-review"));
        approve(
            &room,
            &proposal,
            digest(&room, &proposal),
            head(&room, main),
            "three-bases-approved",
        )
        .unwrap();
        let bolt = room.item(main, "bolt").unwrap();
        assert_eq!(bolt.title, "shared bolt");
        assert_eq!(bolt.shelf, "B2");
        assert_eq!(room.item(main, "nut").unwrap().title, "wing nut");
    });
}

#[test]
fn disagreeing_crossing_resolutions_remain_disputed_until_the_sides_agree() {
    on_each_medium("disputed-crossing", |room| {
        let side = retitled_apart(&room);
        let main = room.main();
        let old_main = room.cut(main, "old-main");
        let old_side = room.cut(side, "old-side");
        for (into, from, request) in [
            (main, old_side, "main-resolution"),
            (side, old_main, "side-resolution"),
        ] {
            let proposal =
                resolved_by_source(&room, conflicted(propose(&room, into, from, request)));
            room.session()
                .branches()
                .approve_merge(
                    into,
                    &proposal,
                    digest(&room, &proposal),
                    head(&room, into),
                    key(request),
                )
                .unwrap();
        }
        let [conflict] = room.conflicts(main, side).try_into().expect("one conflict");
        assert_eq!(conflict.kind(), ConflictKind::BothModified);
        assert!(conflict.bases_disagree());
        room.edit(main, "bolt", retitle("agreed bolt"));
        room.edit(side, "bolt", retitle("agreed bolt"));
        let room = room.reopened();
        let proposal = proposed(propose(&room, room.main(), room.branch("side"), "agreed"));
        approve(
            &room,
            &proposal,
            digest(&room, &proposal),
            head(&room, room.main()),
            "agreed-approved",
        )
        .unwrap();
        assert_eq!(room.item(room.main(), "bolt").unwrap().title, "agreed bolt");
    });
}

#[test]
fn an_edit_after_matching_crossing_resolutions_is_one_sided() {
    on_each_medium("matching-crossing", |room| {
        let side = retitled_apart(&room);
        let main = room.main();
        let old_main = room.cut(main, "old-main");
        let old_side = room.cut(side, "old-side");
        let session = room.session();
        let branches = session.branches();
        for (into, from, request) in [
            (main, old_side, "main-resolution"),
            (side, old_main, "side-resolution"),
        ] {
            let mut review = conflicted(propose(&room, into, from, request));
            let field = review.next_unresolved(&session).unwrap().unwrap();
            let keep = if into == main {
                field.take_target()
            } else {
                field.take_source()
            };
            review.resolve_field(&session, keep.unwrap()).unwrap();
            let proposal = resolved_by_source(&room, review);
            branches
                .approve_merge(
                    into,
                    &proposal,
                    digest(&room, &proposal),
                    head(&room, into),
                    key(request),
                )
                .unwrap();
        }
        assert_eq!(room.item(main, "bolt").unwrap().title, "main bolt");
        assert_eq!(room.item(side, "bolt").unwrap().title, "main bolt");
        room.edit(side, "bolt", retitle("restored side bolt"));
        let room = room.reopened();
        let proposal = proposed(propose(
            &room,
            room.main(),
            room.branch("side"),
            "follow-up",
        ));
        approve(
            &room,
            &proposal,
            digest(&room, &proposal),
            head(&room, room.main()),
            "follow-up-approved",
        )
        .unwrap();
        assert_eq!(
            room.item(room.main(), "bolt").unwrap().title,
            "restored side bolt"
        );
    });
}
