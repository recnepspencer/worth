//! Naming a commit by its identity, a branch by its name, and a head by
//! its branch.
use worth_query_host::facade::branches::{CommitId, SemanticDiff};

use super::*;

fn title(title: &str) -> Edit {
    Edit::Retitle(title.to_owned())
}

fn reference(name: &str) -> RefSpec {
    RefSpec::Branch(named(name))
}

/// The preview of a merge, and the one base it is of.
fn previewed(room: &Stockroom, into: Branch, from: Branch) -> (MergePreview, CommitId) {
    let Ok(PreviewOutcome::Preview(preview)) = room.preview(into, from) else {
        panic!("the preview decides");
    };
    let [base] = *preview.bases() else {
        panic!("one base: {:?}", preview.bases());
    };
    (preview, base)
}

/// What each side did since the base a preview names.
fn since_base(room: &Stockroom, into: &str, from: &str) -> [SemanticDiff; 2] {
    let (_, base) = previewed(room, room.branch(into), room.branch(from));
    let session = room.session();
    let branches = session.branches();
    [into, from].map(|side| {
        branches
            .diff(&RefSpec::Commit(base), &reference(side))
            .expect("the base is compared with either side")
    })
}

#[test]
fn a_merge_base_is_compared_with_each_side_and_after_a_merge_with_the_next_base() {
    on_each_medium("base-diff", |room| {
        room.cut(room.main(), "one");
        room.cut(room.main(), "other");
        room.edit(room.branch("one"), "bolt", title("long bolt"));
        room.edit(room.branch("other"), "nut", title("wing nut"));
        for diff in since_base(&room, "one", "other") {
            assert_eq!(diff.changes().len(), 1, "{:?}", diff.changes());
        }
        room.merged(room.branch("one"), room.branch("other"));

        // Now the base is a commit `one` holds as a merged parent alone.
        room.edit(room.branch("one"), "bolt", Edit::Reshelve("B2".to_owned()));
        room.edit(room.branch("other"), "nut", Edit::Reshelve("C3".to_owned()));
        let room = room.reopened();
        let [one, other] = since_base(&room, "one", "other");
        assert_eq!(one.changes().len(), 2, "{:?}", one.changes());
        assert_eq!(other.changes().len(), 1, "{:?}", other.changes());
    });
}

#[test]
fn a_commit_of_neither_compared_history_is_not_found() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.cut(main, "other");
        room.edit(side, "bolt", title("long bolt"));
        room.cut(side, "further");
        room.edit(room.branch("further"), "bolt", title("hex bolt"));
        // Where `further` was cut, which neither `main` nor `other` holds.
        let (_, edited) = previewed(&room, side, room.branch("further"));
        let session = room.session();
        let branches = session.branches();
        let commit = RefSpec::Commit(edited);
        let found = branches.diff(&reference("other"), &commit);
        assert!(
            matches!(found, Err(BranchDenial::NotAnAncestor)),
            "{found:?}"
        );
        let found = branches.diff_within(&program::reviewable(), &commit, &reference("side"));
        assert!(
            matches!(found, Err(BranchDenial::HistoryNotDisclosed)),
            "{found:?}"
        );
        let found = branches.diff(&commit, &reference("side"));
        assert!(found.is_ok_and(|diff| diff.changes().is_empty()));
    });
}

#[test]
fn a_branch_is_found_by_its_name() {
    on_each_medium("by-name", |room| {
        let side = room.cut(room.main(), "eco/rev-b");
        room.edit(side, "bolt", title("long bolt"));
        let room = room.reopened();
        let session = room.session();
        let branches = session.branches();
        let found = branches.branch(&named("eco/rev-b")).unwrap();
        let found = found.expect("the branch is live");
        assert_eq!(found.name(), "eco/rev-b");
        assert_eq!(found.branch(), room.branch("eco/rev-b"));
        assert_eq!(
            found.revision(),
            branches.observe(found.branch()).unwrap().revision()
        );
        assert!(branches.branch(&named("eco/rev-c")).unwrap().is_none());
        branches.delete_branch(&named("eco/rev-b")).unwrap();
        assert!(branches.branch(&named("eco/rev-b")).unwrap().is_none());
    });
}

/// The serving branch has no name a reference could be spelled with.
#[test]
fn what_each_side_did_is_read_by_their_base_and_without_a_preview() {
    on_each_medium("base-of-heads", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(main, "nut", title("wing nut"));
        room.edit(side, "bolt", title("long bolt"));
        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        let session = room.session();
        let branches = session.branches();
        let heads = [RefSpec::Head(main), RefSpec::Head(side)];
        let bases = branches.merge_bases(&heads[0], &heads[1]).unwrap();
        let [base] = bases[..] else {
            panic!("one base: {bases:?}");
        };
        for head in &heads {
            let diff = branches.diff(&RefSpec::Commit(base), head).unwrap();
            assert_eq!(diff.changes().len(), 1, "{:?}", diff.changes());
        }
        let shown = branches.diff_within(&program::reviewable(), &heads[0], &heads[1]);
        assert!(shown.is_ok_and(|diff| diff.changes().len() == 2));

        // A branch the other holds already is the base of both.
        room.merged(main, side);
        let bases = branches.merge_bases(&heads[0], &heads[1]).unwrap();
        assert_eq!(bases.len(), 1);
        assert!(matches!(
            room.preview(main, side),
            Ok(PreviewOutcome::AlreadyCurrent)
        ));
    });
}

/// A preview asked for the target's side carries what the target changed since
/// the preview's own base, read in the same admitted operation, and every
/// inspection value serializes for display without a mirror type.
#[test]
fn a_preview_carries_the_targets_own_changes_since_its_base() {
    fn shown<T: serde::Serialize>(_: &T) {}
    on_each_medium("target-side", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(main, "nut", title("wing nut"));
        room.edit(side, "bolt", title("long bolt"));
        let (plain, base) = previewed(&room, main, side);
        assert!(
            plain.target_changes().is_none(),
            "a plain preview pays for no diff"
        );
        let session = room.session();
        let branches = session.branches();
        let Ok(PreviewOutcome::Preview(preview)) =
            branches.preview_merge_with_target_changes(main, side)
        else {
            panic!("the preview decides");
        };
        let expected = branches
            .diff(&RefSpec::Commit(base), &RefSpec::Head(main))
            .unwrap();
        assert_eq!(expected.changes().len(), 1);
        assert_eq!(preview.target_changes(), Some(expected.changes()));
        assert_eq!(
            preview.changes(),
            plain.changes(),
            "the merge's own changes are unchanged"
        );
        assert_ne!(preview.target_changes(), Some(preview.changes()));
        shown(&preview);
        shown(&expected);
        shown(&preview.conflicts());
        shown(&branches.observe(main).unwrap());
    });
}
