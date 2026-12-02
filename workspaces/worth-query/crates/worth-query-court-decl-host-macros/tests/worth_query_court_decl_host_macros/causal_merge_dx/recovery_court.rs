//! A recomputation cut short after its settlement is finished from the target's
//! history alone: after a reopen, by `recompute_outputs`, and by approving the
//! same review again. The footprint owed is one only the side ever measured,
//! so nothing on the target marks it out of date.
use worth_query_host::facade::branches::{
    AspectValue, BranchName, BranchRequestKey, MergeOutcome, PreviewOutcome, ProposeOutcome,
    RecomputedOutputs,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

use super::creation::AddPart;
use super::measure::refusing_to_measure;
use super::*;

const NEW_PART: AddPart = AddPart {
    owner: 1,
    part: 4,
    width: 3,
    depth: 5,
};

/// A side branch that added part 4 and measured it. Main never had it.
fn side_with_a_measured_part(workshop: &Workshop, session: &Session<'_>) -> Branch {
    let branches = session.branches();
    let at = branches.observe(session.branch()).unwrap().revision();
    let side = branches
        .create_branch(session.branch(), &BranchName::new("side").unwrap(), at)
        .unwrap()
        .branch();
    let on_side = session.clone().on_branch(side);
    on_side.run(NEW_PART).expect("the side adds the part");
    assert_eq!(measure(workshop, &on_side, 4), 1, "the side measures it");
    side
}

fn keys(outputs: &RecomputedOutputs) -> Vec<&AspectValue> {
    outputs.recomputed().iter().map(|one| one.key()).collect()
}

fn owed(outputs: &RecomputedOutputs) -> Vec<&AspectValue> {
    let unsettled = outputs.unsettled().iter();
    unsettled.map(|one| one.output().key()).collect()
}

#[test]
fn a_directory_recomputation_cut_short_is_finished_from_history_after_a_reopen() {
    let path = temp_home("recovery");
    let workshop = Workshop::open(Some(&path));
    let session = workshop.session();
    let (branches, main) = (session.branches(), session.branch());
    let side = side_with_a_measured_part(&workshop, &session);
    let preview = match branches.preview_merge(main, side) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the preview decides: {other:?}"),
    };
    let merged = refusing_to_measure(|| branches.merge(main, side, preview.review().unwrap()));
    let Ok(MergeOutcome::Merged {
        commit, recomputed, ..
    }) = &merged
    else {
        panic!("the branches merge: {merged:?}");
    };
    assert!(commit.is_some(), "the merge commit is disclosed");
    assert_eq!(owed(recomputed), [&AspectValue::UInt64(4)]);
    assert_eq!(
        footprint(&session, 4),
        None,
        "the side's footprint is not merged"
    );
    drop(session);
    workshop.close();

    let reopened = Workshop::open(Some(&path));
    let session = reopened.session();
    let (branches, main) = (session.branches(), session.branch());
    let finished = branches.recompute_outputs(main);
    assert_eq!(keys(&finished), [&AspectValue::UInt64(4)], "{finished:?}");
    assert!(finished.is_complete(), "{finished:?}");
    let head = branches.observe(main).unwrap().revision();
    assert_eq!(finished.settled_revision(), Some(head));
    assert_eq!(footprint(&session, 4), Some(3 * 5));
    drop(session);
    reopened.close();
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn approving_a_review_again_derives_what_the_first_approval_left_unsettled() {
    let workshop = Workshop::open(None);
    let session = workshop.session();
    let (branches, main) = (session.branches(), session.branch());
    let side = side_with_a_measured_part(&workshop, &session);
    let key = |name| BranchRequestKey::new(name).unwrap();
    let at = branches.observe(main).unwrap().revision();
    let proposal = match branches.propose_merge(main, at, side, key("approve")) {
        Ok(ProposeOutcome::Proposed(proposal)) => proposal,
        Ok(_) => panic!("the merge proposes without a conflict"),
        Err(denial) => panic!("the merge is proposed: {denial:?}"),
    };
    let digest = branches.review_packet(proposal.id()).unwrap().digest();
    let approve = || branches.approve_merge(main, &proposal, digest, at, key("settle"));
    let first = refusing_to_measure(approve).expect("the approval settles");
    assert_eq!(owed(first.recomputation()), [&AspectValue::UInt64(4)]);
    assert!(
        first.settled_commit().is_some(),
        "the merge commit is disclosed"
    );
    assert_eq!(footprint(&session, 4), None);

    let again = approve().expect("approving again answers where it landed");
    assert_eq!(keys(again.recomputation()), [&AspectValue::UInt64(4)]);
    assert!(again.recomputation().is_complete());
    let head = branches.observe(main).unwrap().revision();
    assert_eq!(
        again.settled_revision(),
        head,
        "the revision a next move expects"
    );
    assert_eq!(again.settled_commit(), first.settled_commit());
    assert_eq!(footprint(&session, 4), Some(3 * 5));
}

#[test]
fn a_principal_that_may_not_read_branches_learns_no_owed_output_from_recomputing() {
    let workshop = Workshop::open(None);
    let session = workshop.session();
    let (branches, main) = (session.branches(), session.branch());
    let side = side_with_a_measured_part(&workshop, &session);
    let preview = match branches.preview_merge(main, side) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the preview decides: {other:?}"),
    };
    let merged = refusing_to_measure(|| branches.merge(main, side, preview.review().unwrap()));
    assert!(
        matches!(merged, Ok(MergeOutcome::Merged { .. })),
        "{merged:?}"
    );

    let visitor = workshop.visitor();
    let refused = visitor.branches().recompute_outputs(main);
    assert!(refused.undecided().is_some(), "{refused:?}");
    assert!(refused.recomputed().is_empty() && refused.unsettled().is_empty());
    assert_eq!(refused.settled_revision(), None);
    assert_eq!(footprint(&session, 4), None, "nothing was derived");

    let finished = branches.recompute_outputs(main);
    assert_eq!(keys(&finished), [&AspectValue::UInt64(4)], "{finished:?}");
}

#[test]
fn a_revert_of_a_merge_commit_cut_short_is_finished_against_the_parent_it_named() {
    use super::program::{DEPTH, WIDTH};
    use super::sizing::Widen;
    use worth_query_host::facade::branches::{CherryPickParent, PatchOutcome, RefSpec};

    let workshop = Workshop::open(None);
    let session = workshop.session();
    let (branches, main) = (session.branches(), session.branch());
    assert_eq!(measure(&workshop, &session, 2), 1);
    let head = |of| branches.observe(of).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), head(main))
        .unwrap()
        .branch();
    session
        .clone()
        .on_branch(side)
        .run(Widen { part: 2, width: 4 })
        .unwrap();
    let preview = match branches.preview_merge(main, side) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the preview decides: {other:?}"),
    };
    let merged = branches.merge(main, side, preview.review().unwrap());
    let Ok(MergeOutcome::Merged {
        commit: Some(merge),
        ..
    }) = merged
    else {
        panic!("the branches merge: {merged:?}");
    };
    assert_eq!(footprint(&session, 2), Some(4 * DEPTH));

    let undo = RefSpec::History(merge);
    let reverted = refusing_to_measure(|| {
        branches.revert_commit(main, head(main), &undo, CherryPickParent::Mainline(0))
    });
    let Ok(PatchOutcome::Applied { recomputed, .. }) = &reverted else {
        panic!("the merge is reverted: {reverted:?}");
    };
    assert_eq!(owed(recomputed), [&AspectValue::UInt64(2)]);

    let finished = branches.recompute_outputs(main);
    assert_eq!(keys(&finished), [&AspectValue::UInt64(2)], "{finished:?}");
    assert!(finished.is_complete(), "{finished:?}");
    assert_eq!(footprint(&session, 2), Some(WIDTH * DEPTH));
}

/// Reverting a merge against what was merged into it (`Mainline(1)`) undoes the
/// target's own change, not the source's. Finishing that revert derives what
/// the revert moved, against the parent its settlement named: the part main
/// widened, and not the source's part the merge still owes.
#[test]
fn a_revert_of_a_merge_against_its_merged_source_is_finished_against_that_parent() {
    use super::program::{DEPTH, WIDTH};
    use super::sizing::Widen;
    use worth_query_host::facade::branches::{CherryPickParent, PatchOutcome, RefSpec};

    let workshop = Workshop::open(None);
    let session = workshop.session();
    let (branches, main) = (session.branches(), session.branch());
    let head = |of| branches.observe(of).unwrap().revision();
    let side = side_with_a_measured_part(&workshop, &session);
    session.run(Widen { part: 2, width: 4 }).unwrap();
    assert_eq!(measure(&workshop, &session, 2), 1);
    let preview = match branches.preview_merge(main, side) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the preview decides: {other:?}"),
    };
    let merged = refusing_to_measure(|| branches.merge(main, side, preview.review().unwrap()));
    let Ok(MergeOutcome::Merged {
        commit: Some(merge),
        recomputed,
        ..
    }) = merged
    else {
        panic!("the branches merge: {merged:?}");
    };
    let merge_owes = owed(&recomputed);
    assert!(
        merge_owes.contains(&&AspectValue::UInt64(4)),
        "{merge_owes:?}"
    );

    let undo = RefSpec::History(merge);
    let reverted = refusing_to_measure(|| {
        branches.revert_commit(main, head(main), &undo, CherryPickParent::Mainline(1))
    });
    let Ok(PatchOutcome::Applied { recomputed, .. }) = &reverted else {
        panic!("the merge is reverted against its source: {reverted:?}");
    };
    assert_eq!(
        owed(recomputed),
        [&AspectValue::UInt64(2)],
        "{recomputed:?}"
    );
    assert_eq!(part(&session, 2).width, WIDTH, "main's widening is undone");
    assert_eq!(
        part(&session, 4).width,
        NEW_PART.width,
        "the source's part stays"
    );

    let finished = branches.recompute_outputs(main);
    assert_eq!(keys(&finished), [&AspectValue::UInt64(2)], "{finished:?}");
    assert!(finished.is_complete(), "{finished:?}");
    assert_eq!(footprint(&session, 2), Some(WIDTH * DEPTH));
    assert_eq!(
        footprint(&session, 4),
        None,
        "the merge's debt is not the revert's"
    );
}
