//! A part both branches added under one key is one record with two identities.
//! The footprint the source measured is derived again on the target, found by
//! that key rather than by the source's identity. A part only the source added
//! is born on the target with no footprint, and the merge derives one for it.
use worth_query_host::facade::branches::{AspectValue, BranchName, MergeOutcome, PreviewOutcome};

use super::creation::AddPart;
use super::*;

#[test]
fn a_part_both_branches_added_has_its_source_footprint_derived_by_key() {
    let workshop = Workshop::open(None);
    let session = workshop.session();
    let branches = session.branches();
    let main = session.branch();
    let at = branches.observe(main).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), at)
        .unwrap()
        .branch();
    let on_side = session.clone().on_branch(side);
    let add = AddPart {
        owner: 1,
        part: 4,
        width: 3,
        depth: 5,
    };
    session.run(add.clone()).expect("main adds the part");
    on_side.run(add).expect("the side adds the same part");
    assert_eq!(
        measure(&workshop, &on_side, 4),
        1,
        "only the side measures it"
    );
    // A footprint measured the first time settles on the next demand.
    assert_eq!(measure(&workshop, &on_side, 4), 1);
    assert_eq!(measure(&workshop, &on_side, 4), 0);
    assert_eq!(footprint(&session, 4), None);

    let preview = match branches.preview_merge(main, side) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the preview decides: {other:?}"),
    };
    let merged = branches.merge(main, side, preview.review().unwrap());
    let Ok(MergeOutcome::Merged { recomputed, .. }) = &merged else {
        panic!("the parts correspond and merge: {merged:?}");
    };
    let keys: Vec<_> = recomputed
        .recomputed()
        .iter()
        .map(|one| one.key())
        .collect();
    assert_eq!(keys, [&AspectValue::UInt64(4)], "{recomputed:?}");
    assert!(recomputed.is_complete(), "{recomputed:?}");
    assert_eq!(footprint(&session, 4), Some(3 * 5));
    // The first demand after the merge finds the footprint already current.
    assert_eq!(
        measure(&workshop, &session, 4),
        0,
        "the derived footprint is current"
    );
}

#[test]
fn a_part_only_the_side_added_is_born_on_main_and_measured_there() {
    let workshop = Workshop::open(None);
    let session = workshop.session();
    let branches = session.branches();
    let main = session.branch();
    let at = branches.observe(main).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), at)
        .unwrap()
        .branch();
    let on_side = session.clone().on_branch(side);
    let add = AddPart {
        owner: 1,
        part: 5,
        width: 4,
        depth: 2,
    };
    on_side.run(add).expect("the side adds the part");
    assert_eq!(
        measure(&workshop, &on_side, 5),
        1,
        "only the side measures it"
    );
    let preview = match branches.preview_merge(main, side) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the preview decides: {other:?}"),
    };
    let merged = branches.merge(main, side, preview.review().unwrap());
    let Ok(MergeOutcome::Merged { recomputed, .. }) = &merged else {
        panic!("the part merges: {merged:?}");
    };
    let keys: Vec<_> = recomputed
        .recomputed()
        .iter()
        .map(|one| one.key())
        .collect();
    assert_eq!(keys, [&AspectValue::UInt64(5)], "{recomputed:?}");
    assert!(recomputed.is_complete(), "{recomputed:?}");
    assert_eq!(footprint(&session, 5), Some(4 * 2));
}

#[test]
fn picking_a_retired_part_publishes_its_footprint_in_the_same_commit() {
    use super::atomic_merge_court::{merge, reopen};
    use super::fresh_recomputation_court::DEFER_RECOMPUTATION;
    use worth_query_host::facade::branches::{
        CherryPickOptions, CherryPickParent, PatchOutcome, RefSpec,
    };

    for directory in [None, Some(temp_home("reapplied-part-footprint"))] {
        let workshop = Workshop::open(directory.as_deref());
        let session = workshop.session();
        let branches = session.branches();
        let main = session.branch();
        let head = || branches.observe(main).unwrap().revision();
        let head_commit = || {
            branches
                .merge_bases(&RefSpec::Head(main), &RefSpec::Head(main))
                .unwrap()[0]
        };
        let side = branches
            .create_branch(main, &BranchName::new("side").unwrap(), head())
            .unwrap()
            .branch();
        let on_side = session.clone().on_branch(side);
        on_side
            .run(AddPart {
                owner: 1,
                part: 5,
                width: 4,
                depth: 2,
            })
            .unwrap();
        assert_eq!(measure(&workshop, &on_side, 5), 1);

        let landing = branches
            .create_branch(main, &BranchName::new("landing").unwrap(), head())
            .unwrap()
            .branch();
        let on_landing = session.clone().on_branch(landing);
        assert!(matches!(
            merge(&on_landing, side),
            MergeOutcome::Merged { .. }
        ));
        assert_eq!(footprint(&on_landing, 5), Some(8));
        let source = on_landing.branches().disclose_head(landing).unwrap();

        // Carry the authored part onto main without taking custody of the side's output.
        let merged = DEFER_RECOMPUTATION.with(|defer| {
            defer.set(true);
            let merged = merge(&session, side);
            defer.set(false);
            merged
        });
        assert!(matches!(merged, MergeOutcome::Merged { .. }));
        assert_eq!(part(&session, 5).width, 4);
        assert_eq!(footprint(&session, 5), None);

        let undo = branches
            .revert_commit(
                main,
                head(),
                &RefSpec::Commit(head_commit()),
                CherryPickParent::Mainline(0),
            )
            .unwrap();
        assert!(undo.settled_revision().is_some());
        assert!(session.query(super::schema::ReadPart { part: 5 }).is_err());
        let before = head();
        let checkpoint = branches
            .open_change_stream(main, None)
            .unwrap()
            .checkpoint();
        let picked = on_landing
            .branches()
            .cherry_pick(
                main,
                before,
                &RefSpec::History(source),
                CherryPickParent::Mainline(0),
                CherryPickOptions::default().allow_redundant_pick(),
            )
            .unwrap();
        let PatchOutcome::Applied { recomputed, .. } = &picked else {
            panic!("the pick restores the retired part: {picked:?}");
        };
        assert_eq!(footprint(&session, 5), Some(8), "{picked:?}");
        assert_eq!(
            recomputed
                .recomputed()
                .iter()
                .map(|entry| entry.key())
                .collect::<Vec<_>>(),
            [&AspectValue::UInt64(5)]
        );
        assert_eq!(head().get(), before.get() + 1);
        drop(on_landing);
        drop(on_side);
        drop(session);

        let workshop = reopen(workshop, directory.as_deref());
        let session = workshop.session();
        assert_eq!(footprint(&session, 5), Some(8));
        assert_eq!(
            session
                .branches()
                .open_change_stream(session.branch(), Some(&checkpoint))
                .unwrap()
                .commits()
                .len(),
            1
        );
        assert_eq!(measure(&workshop, &session, 5), 0);
        drop(session);
        workshop.close();
        if let Some(path) = directory {
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}
