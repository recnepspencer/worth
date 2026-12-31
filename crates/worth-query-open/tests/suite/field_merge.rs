//! A branch merge is three-way per field: edits of different fields of one
//! row on two branches both land, and only one field both sides changed
//! differently conflicts.

use worth_query_decl::Ability;
use worth_query_host::{Acted, Conflict, Run, Session, SnapshotRead, MAIN};
use worth_query_ops::MergeDecision;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{OpsSessionBranchesExt, OpsSessionExt};

use super::fixture::{editor_home, principal, Cad, Part, EDITOR};

fn merger_and_bolt() -> (
    worth_query_host::Home<Cad>,
    Session<Cad>,
    worth_query_decl::EntityRef<Part>,
) {
    let (home, _) = editor_home();
    let rights = [EDITOR, &[Ability::Merge]].concat();
    let merger = home.session(principal(&home, "merger", &rights)).unwrap();
    let (bolt, _) = merger
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap();
    (home, merger, bolt)
}

#[test]
fn edits_of_different_fields_of_one_row_merge_without_conflict() {
    let (_home, merger, bolt) = merger_and_bolt();
    let feature = merger.branches().create("feature").unwrap();
    merger.branches().switch(feature).unwrap();
    merger
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: bolt,
            x: 5,
        }))
        .and_then(Acted::executed)
        .unwrap();
    merger.branches().switch(MAIN).unwrap();
    merger
        .act(Run::fresh(crate::suite::fixture::SetPartY {
            part: bolt,
            y: 6,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let review = merger
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(feature))
        .unwrap();
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    merger
        .branches()
        .merge_branch(feature, Some(review.digest().unwrap()), None)
        .unwrap();
    let merged = merger.pin().unwrap().view(bolt).unwrap();
    assert_eq!((merged.x, merged.y), (5, 6));
    use worth_query_ops::TransactionKind;
    let pin = merger.pin().unwrap();
    let merge = pin.commit();
    let source = pin.why_merged(bolt, Part::X).unwrap().unwrap();
    assert_eq!(source.source_branch, Some(feature));
    assert_eq!(source.decision, MergeDecision::TookSource);
    assert_eq!(
        pin.why_merged(bolt, Part::Y).unwrap().unwrap().decision,
        MergeDecision::KeptTarget
    );
    assert_eq!(pin.why_merged(bolt, Part::NAME).unwrap(), None);
    let revision = &pin.why_changed(bolt, Part::X, 1).unwrap()[0];
    assert_eq!(revision.merge_decision, Some(source.decision));
    assert_eq!(
        (revision.kind, revision.after),
        (TransactionKind::Merge, Some(5))
    );
    merger
        .history()
        .undo(&merger.branch_head().unwrap())
        .unwrap();
    assert_eq!(merger.pin().unwrap().view(bolt).unwrap().x, 0);
    merger.branches().reapply_undone_merge(merge).unwrap();
    let pin = merger.pin().unwrap();
    assert_eq!(pin.view(bolt).unwrap().x, 5);
    let record = merger.commit_info(pin.commit()).unwrap().unwrap();
    assert_eq!(record.replayed_from(), Some(merge));
    assert_eq!(
        pin.why_changed(bolt, Part::X, 1).unwrap()[0].replayed_from,
        Some(merge)
    );
    let reapplied = pin.commit();
    merger.branches().revert_commit(reapplied).unwrap();
    let reverted = merger.pin().unwrap();
    assert_eq!(reverted.view(bolt).unwrap().x, 0);
    assert_eq!(reverted.why_merged(bolt, Part::X).unwrap(), None);
    assert_eq!(
        reverted.why_changed(bolt, Part::X, 1).unwrap()[0].replayed_from,
        Some(reapplied)
    );
    merger.branches().reapply_undone_merge(reapplied).unwrap();
    assert_eq!(
        merger.pin().unwrap().why_merged(bolt, Part::X).unwrap(),
        Some(source)
    );
}

#[test]
fn one_field_both_sides_changed_differently_still_conflicts() {
    let (_home, merger, bolt) = merger_and_bolt();
    let feature = merger.branches().create("feature").unwrap();
    merger.branches().switch(feature).unwrap();
    merger
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: bolt,
            x: 5,
        }))
        .and_then(Acted::executed)
        .unwrap();
    merger.branches().switch(MAIN).unwrap();
    merger
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: bolt,
            x: 7,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let review = merger
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(feature))
        .unwrap();
    assert!(matches!(review.conflicts(), [Conflict::Field { .. }]));
}
