//! S12: a shared branch undoes a merge by reverting it, and merging the same
//! source again is refused until the undone merge is reapplied by choice.
use worth_query_host::facade::branches::{
    CherryPickParent, CommitId, CommitProvenanceKind, MergeOccurrenceState, MergeOptions,
};

use super::reviewing::*;
use super::*;

/// A head is its own only merge base, which names its commit.
fn head_commit(room: &Stockroom, branch: Branch) -> CommitId {
    *room
        .session()
        .branches()
        .merge_bases(&RefSpec::Head(branch), &RefSpec::Head(branch))
        .expect("a head is its own base")
        .first()
        .expect("one base")
}

#[test]
fn reverting_a_merge_undoes_it_and_only_an_explicit_reapply_brings_it_back() {
    on_each_medium("merge-undo", |room| {
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", retitle("side bolt"));
        room.merged(room.main(), side);
        let main = room.main();
        let merge = head_commit(&room, main);
        let branches = |room: &Stockroom| {
            let made = room.session().branches().commit_provenance(main, &merge).unwrap();
            let state = room.session().branches().merge_occurrence(main, &merge).unwrap();
            (made.map(|made| made.kind), state)
        };
        assert_eq!(branches(&room), (Some(CommitProvenanceKind::Merge), Some(MergeOccurrenceState::Active)));

        let at = head(&room, main);
        let reverted = room
            .session()
            .branches()
            .revert_commit(main, at, &RefSpec::Commit(merge), CherryPickParent::Mainline(0))
            .expect("the merge reverts");
        assert!(reverted.settled_revision().is_some());
        assert_eq!(room.item(main, "bolt").unwrap().title, "bolt");
        let undo = head_commit(&room, main);
        let undone = MergeOccurrenceState::Undone {
            undo_commit: undo.ordinal(),
        };
        // The undone state outlives the process that recorded it.
        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        assert_eq!(branches(&room).1, Some(undone));

        let refused = room.preview(main, side).unwrap_err();
        let BranchDenial::PreviouslyUndoneMerge { undo_commit } = refused else {
            panic!("merging again is refused: {refused:?}");
        };
        assert_eq!(undo_commit, undo.ordinal());
        let proposed = room
            .session()
            .branches()
            .propose_merge(main, head(&room, main), side, key("again"));
        assert!(matches!(proposed, Err(BranchDenial::PreviouslyUndoneMerge { .. })));
        assert_eq!(room.item(main, "bolt").unwrap().title, "bolt", "nothing moved");

        let previewed = room.preview(main, side);
        assert!(
            matches!(previewed, Err(BranchDenial::PreviouslyUndoneMerge { .. })),
            "a preview does not call an undone merge current: {previewed:?}"
        );
        let at = head(&room, main);
        let reapplied = room.session().branches().reapply_undone_merge(
            main,
            side,
            at,
            MergeOptions::default().reapply_undone_merge(undo_commit),
        );
        assert!(matches!(reapplied, Ok(MergeOutcome::Merged { .. })), "{reapplied:?}");
        assert_eq!(room.item(main, "bolt").unwrap().title, "side bolt");
        let reapply = head_commit(&room, main);
        let made = room.session().branches().commit_provenance(main, &reapply).unwrap();
        assert_eq!(made.map(|made| made.kind), Some(CommitProvenanceKind::Reapply));
        assert_eq!(
            branches(&room).1,
            Some(MergeOccurrenceState::Reapplied {
                reapply_commit: reapply.ordinal()
            })
        );
    });
}

/// Personal undo forks the timeline at an earlier revision; the later one stays
/// on its branch to return to, across reopen.
#[test]
fn a_personal_undo_is_a_branch_cut_at_an_earlier_revision() {
    on_each_medium("personal-undo", |room| {
        let draft = room.cut(room.main(), "draft");
        let before = head(&room, draft);
        room.edit(draft, "bolt", retitle("draft bolt"));
        room.session()
            .branches()
            .create_branch(draft, &named("draft/undo-1"), before)
            .expect("the earlier revision is retained");
        let room = room.reopened();
        let (draft, undone) = (room.branch("draft"), room.branch("draft/undo-1"));
        assert_eq!(room.item(undone, "bolt").unwrap().title, "bolt");
        assert_eq!(room.item(draft, "bolt").unwrap().title, "draft bolt", "redo stays");
    });
}
