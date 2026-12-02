//! Disjoint edits of one part merge; only the footprint the merge moved is
//! measured again, and what the source measured itself is set aside.
use worth_query_host::facade::branches::{AspectValue, BranchName, MergeOutcome, PreviewOutcome};

use super::program::PART_IDS;
use super::sizing::{Deepen, Widen};
use super::*;

fn merge_side_into_main(workshop: &Workshop) {
    let session = workshop.session();
    let branches = session.branches();
    let main = session.branch();
    for id in PART_IDS {
        assert_eq!(measure(workshop, &session, id), 1, "the first measure");
    }
    let at = branches.observe(main).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), at)
        .unwrap()
        .branch();
    let on_side = session.clone().on_branch(side);
    session.run(Widen { part: 1, width: 5 }).unwrap();
    session.run(Widen { part: 2, width: 4 }).unwrap();
    on_side.run(Deepen { part: 2, depth: 7 }).unwrap();
    for (on, id) in [(&session, 1), (&session, 2), (&on_side, 2)] {
        assert_eq!(measure(workshop, on, id), 1, "each side measures its own");
    }

    // The target's footprints are all current when the merge begins.
    for id in PART_IDS {
        measure(workshop, &session, id);
    }
    let preview = match branches.preview_merge(main, side) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the preview decides: {other:?}"),
    };
    let derived: Vec<_> = preview
        .derived_outputs()
        .iter()
        .map(|one| one.family())
        .collect();
    assert_eq!(
        derived, ["part-footprint"; 2],
        "both sides' measures are set aside"
    );
    let merged = branches.merge(main, side, preview.review().unwrap());
    let Ok(MergeOutcome::Merged {
        revision,
        recomputed,
        ..
    }) = &merged
    else {
        panic!("the authored edits merge: {merged:?}");
    };
    let head = branches.observe(main).unwrap().revision();
    assert_eq!(*revision, head, "a next move expects the merge's revision");
    let keys: Vec<_> = recomputed
        .recomputed()
        .iter()
        .map(|one| one.key())
        .collect();
    assert_eq!(keys, [&AspectValue::UInt64(2)], "only the moved footprint");
    assert!(recomputed.is_complete(), "{recomputed:?}");
    assert_eq!(footprint(&session, 2), Some(4 * 7));
    assert_fresh(&session);
    for id in PART_IDS {
        assert_eq!(
            measure(workshop, &session, id),
            0,
            "every footprint is current"
        );
    }
}

#[test]
fn a_memory_merge_measures_again_only_the_footprint_it_moved() {
    merge_side_into_main(&Workshop::open(None));
}

#[test]
fn a_directory_merge_measures_again_only_the_footprint_it_moved_and_reopens_current() {
    let path = temp_home("merge");
    let workshop = Workshop::open(Some(&path));
    merge_side_into_main(&workshop);
    workshop.close();
    let reopened = Workshop::open(Some(&path));
    let session = reopened.session();
    assert_eq!(footprint(&session, 2), Some(4 * 7));
    assert_fresh(&session);
    for id in PART_IDS {
        assert_eq!(
            measure(&reopened, &session, id),
            0,
            "reopened footprints are current"
        );
    }
    reopened.close();
    std::fs::remove_dir_all(path).unwrap();
}
