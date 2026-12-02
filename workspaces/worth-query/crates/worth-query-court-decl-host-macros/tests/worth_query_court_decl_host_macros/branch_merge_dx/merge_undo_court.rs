//! S12: a shared branch undoes a merge by reverting it, and merging the same
//! source again is refused until the undone merge is reapplied by choice.
use worth_query_host::facade::branches::{
    CherryPickParent, CommitId, CommitProvenanceKind, MergeOccurrenceState,
};

use super::reviewing::*;
use super::*;

/// A head is its own only merge base, which names its commit.
pub(super) fn head_commit(room: &Stockroom, branch: Branch) -> CommitId {
    *room
        .session()
        .branches()
        .merge_bases(&RefSpec::Head(branch), &RefSpec::Head(branch))
        .expect("a head is its own base")
        .first()
        .expect("one base")
}

/// Revert `commit` on `branch` against `parent`, and answer the undo's commit.
fn revert(
    room: &Stockroom,
    branch: Branch,
    commit: CommitId,
    parent: CherryPickParent,
) -> CommitId {
    let at = head(room, branch);
    let reverted = room
        .session()
        .branches()
        .revert_commit(branch, at, &RefSpec::Commit(commit), parent)
        .expect("the commit reverts");
    assert!(reverted.settled_revision().is_some());
    head_commit(room, branch)
}

/// Where the merge `merge` of `branch` stands, by commit ordinals, which name a
/// commit across reopen.
fn standing(room: &Stockroom, branch: Branch, merge: CommitId) -> Option<(u8, u64)> {
    let state = room
        .session()
        .branches()
        .merge_occurrence(branch, &merge)
        .unwrap();
    state.map(|state| match state {
        MergeOccurrenceState::Active => (0, 0),
        MergeOccurrenceState::Undone { undo_commit } => (1, undo_commit.ordinal()),
        MergeOccurrenceState::Reapplied { reapply_commit } => (2, reapply_commit.ordinal()),
    })
}

/// The side branch merged into main, and the merge commit.
fn merged_side(room: &Stockroom) -> CommitId {
    let side = room.cut(room.main(), "side");
    room.edit(side, "bolt", retitle("side bolt"));
    room.merged(room.main(), side);
    head_commit(room, room.main())
}

fn undone_by(room: &Stockroom) -> CommitId {
    let refused = room.preview(room.main(), room.branch("side")).unwrap_err();
    let BranchDenial::PreviouslyUndoneMerge { undo_commit } = refused else {
        panic!("the source stands undone: {refused:?}");
    };
    undo_commit
}

#[test]
fn reverting_a_merge_undoes_it_and_only_an_explicit_reapply_brings_it_back() {
    on_each_medium("merge-undo", |room| {
        let merge = merged_side(&room);
        let main = room.main();
        let made = room
            .session()
            .branches()
            .commit_provenance(main, &merge)
            .unwrap();
        assert_eq!(
            made.map(|made| made.kind),
            Some(CommitProvenanceKind::Merge)
        );
        assert_eq!(standing(&room, main, merge), Some((0, 0)));
        let undo = revert(&room, main, merge, CherryPickParent::Mainline(0));
        assert_eq!(room.item(main, "bolt").unwrap().title, "bolt");
        // The undone state outlives the process that recorded it.
        let room = room.reopened();
        let (main, side) = (room.main(), room.branch("side"));
        assert_eq!(standing(&room, main, merge), Some((1, undo.ordinal())));
        let undo_commit = undone_by(&room);
        assert_eq!(undo_commit.ordinal(), undo.ordinal());
        let refused = room.merge(main, side).unwrap_err();
        assert!(
            matches!(refused, BranchDenial::PreviouslyUndoneMerge { .. }),
            "{refused:?}"
        );
        let proposed =
            room.session()
                .branches()
                .propose_merge(main, head(&room, main), side, key("again"));
        assert!(matches!(
            proposed,
            Err(BranchDenial::PreviouslyUndoneMerge { .. })
        ));
        assert_eq!(
            room.item(main, "bolt").unwrap().title,
            "bolt",
            "nothing moved"
        );

        let at = head(&room, main);
        let reapplied = room
            .session()
            .branches()
            .reapply_undone_merge(main, at, &undo_commit);
        assert!(
            matches!(reapplied, Ok(MergeOutcome::Merged { .. })),
            "{reapplied:?}"
        );
        assert_eq!(room.item(main, "bolt").unwrap().title, "side bolt");
        let reapply = head_commit(&room, main);
        let made = room
            .session()
            .branches()
            .commit_provenance(main, &reapply)
            .unwrap();
        assert_eq!(
            made.map(|made| (made.kind, made.origin.ordinal())),
            Some((CommitProvenanceKind::Reapply, undo.ordinal()))
        );
        assert_eq!(standing(&room, main, merge), Some((2, reapply.ordinal())));
    });
}

#[test]
fn reverting_a_reapplied_merge_undoes_it_again() {
    on_each_medium("merge-undo-reapplied", |room| {
        let merge = merged_side(&room);
        let main = room.main();
        let undo = revert(&room, main, merge, CherryPickParent::Mainline(0));
        let at = head(&room, main);
        room.session()
            .branches()
            .reapply_undone_merge(main, at, &undo)
            .unwrap();
        let reapply = head_commit(&room, main);
        let again = revert(&room, main, reapply, CherryPickParent::Single);
        let room = room.reopened();
        let main = room.main();
        assert_eq!(room.item(main, "bolt").unwrap().title, "bolt");
        assert_eq!(standing(&room, main, merge), Some((1, again.ordinal())));
        assert_eq!(
            undone_by(&room).ordinal(),
            again.ordinal(),
            "never silently current"
        );
    });
}

#[test]
fn reverting_the_revert_of_an_undo_undoes_the_merge_again() {
    on_each_medium("merge-undo-twice", |room| {
        let merge = merged_side(&room);
        let main = room.main();
        let undo = revert(&room, main, merge, CherryPickParent::Mainline(0));
        let restored = revert(&room, main, undo, CherryPickParent::Single);
        assert_eq!(room.item(main, "bolt").unwrap().title, "side bolt");
        assert_eq!(standing(&room, main, merge), Some((0, 0)));
        assert!(matches!(
            room.preview(main, room.branch("side")),
            Ok(PreviewOutcome::AlreadyCurrent)
        ));
        let undone = revert(&room, main, restored, CherryPickParent::Single);
        let room = room.reopened();
        let main = room.main();
        assert_eq!(room.item(main, "bolt").unwrap().title, "bolt");
        assert_eq!(standing(&room, main, merge), Some((1, undone.ordinal())));
        assert_eq!(undone_by(&room).ordinal(), undone.ordinal());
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
        assert_eq!(
            room.item(draft, "bolt").unwrap().title,
            "draft bolt",
            "redo stays"
        );
    });
}

/// What made each commit is read back from history before a branch's merges
/// are classified. Thousands of ordinary commits since an undo neither hide it
/// nor keep the branch from being classified: retirement folds them into the
/// history the walk reads, so it still reaches what was read before.
#[test]
fn an_undone_merge_stays_undone_past_thousands_of_ordinary_commits() {
    in_memory(|room| {
        let merge = merged_side(&room);
        let main = room.main();
        let undo = revert(&room, main, merge, CherryPickParent::Mainline(0));
        for _ in 0..4100 {
            room.edit(main, "nut", Edit::Receive(1));
        }
        assert_eq!(undone_by(&room).ordinal(), undo.ordinal());
        assert_eq!(standing(&room, main, merge), Some((1, undo.ordinal())));
    });
}
