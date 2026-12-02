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
    // The merge derived main's footprint for the first time, so it settles on
    // the next demand as the side's did.
    assert_eq!(measure(&workshop, &session, 4), 1);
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
