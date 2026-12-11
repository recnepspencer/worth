//! A switch of branch is told as a delta only when the same authority
//! decides what the reader sees on both branches. A switch to a branch
//! where a deny on the branch, or a relation edge it lacks, hides rows
//! both branches hold alike resets the change stream and rebuilds the live
//! fold, so a row that left sight never lingers and a hidden edit on the
//! branch switched to never shows; a revocation that landed before the
//! switch is never dropped with the subscription the switch replaced, nor
//! by a switch the reader may not follow.

use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, BranchId, Frame, Grant, GrantTarget, Home, Pace, Rights, RowChange, Run,
    Session, MAIN,
};

use super::fixture::{
    editor_home, grant, part, principal, Cad, Doc, Docs, Drive, DriveEdit, Edit, Folder, Part,
    PartsByName, SCOPE, VIEWER,
};
use super::posture_isolation::{drive, refile};

/// An editor's home holding two parts, a `feature` branch forked from
/// `MAIN` holding them alike, and a reader of the shared scope who may
/// enter and read `feature` too.
fn forked() -> (Home<Cad>, Session<Cad>, BranchId) {
    let (home, editor) = editor_home();
    for (name, x) in [("a", 2), ("b", 3)] {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.insert(part(name, x, 1))
            })
            .and_then(Acted::executed)
            .unwrap();
    }
    let feature = editor.branches().create("feature").unwrap();
    let reader = principal(&home, "reader", VIEWER);
    let on_feature = ("reader@feature", reader);
    grant(&home, on_feature, VIEWER, GrantTarget::Branch(feature));
    let reader = home.session(reader).unwrap();
    (home, reader, feature)
}

/// Denies `reader` every row of `branch`, leaving it free to enter.
fn deny_rows_on(home: &Home<Cad>, reader: &Session<Cad>, branch: BranchId) {
    let governance = home.governance();
    let id = governance.grant_id(b"reader denied on the branch");
    let rights = Rights::of(&[Ability::Read]);
    let target = GrantTarget::Branch(branch);
    let denial = Grant::deny(id, reader.principal(), rights, target);
    governance.grant(&denial).unwrap();
}

fn reset(frame: &Frame<u64, Vec<RowChange>>) -> bool {
    matches!(frame, Frame::Reset(_))
}

#[test]
fn a_switch_to_a_branch_denying_the_reader_its_rows_resets_the_change_stream() {
    let (home, reader, feature) = forked();
    let mut stream = reader.changes().unwrap();
    deny_rows_on(&home, &reader, feature);
    reader.branches().switch(feature).unwrap();
    assert!(
        reset(&stream.poll().unwrap()),
        "rows both heads hold alike left the reader's sight: a delta of what differs tells none"
    );
    assert!(reader
        .pin()
        .unwrap()
        .query(PartsByName)
        .unwrap()
        .rows()
        .is_empty());
}

#[test]
fn a_revocation_before_a_switch_resets_the_change_stream() {
    let (home, reader, feature) = forked();
    let mut stream = reader.changes().unwrap();
    let governance = home.governance();
    let scope_grant = governance.grant_id(b"reader");
    governance
        .revoke(GrantTarget::Scope(SCOPE), scope_grant)
        .unwrap();
    reader.branches().switch(feature).unwrap();
    assert!(
        reset(&stream.poll().unwrap()),
        "the revocation landed on the branch left: the switch never drops it"
    );
}

#[test]
fn a_revocation_before_a_switch_the_reader_may_not_follow_still_resets_the_change_stream() {
    let (home, reader, feature) = forked();
    let mut stream = reader.changes().unwrap();
    let governance = home.governance();
    let scope_grant = governance.grant_id(b"reader");
    governance
        .revoke(GrantTarget::Scope(SCOPE), scope_grant)
        .unwrap();
    reader.branches().switch(feature).unwrap();
    let id = governance.grant_id(b"reader barred from the branch");
    let enter = Rights::of(&[Ability::Enter]);
    let bar = Grant::deny(id, reader.principal(), enter, GrantTarget::Branch(feature));
    governance.grant(&bar).unwrap();
    assert!(
        stream.poll().is_err(),
        "the reader may no longer enter the branch"
    );
    reader.branches().switch(MAIN).unwrap();
    assert!(
        reset(&stream.poll().unwrap()),
        "the refused switch left the revocation on the branch the stream stayed on"
    );
}

#[test]
fn a_switch_to_a_branch_denying_the_reader_its_rows_empties_the_live_fold() {
    let (home, reader, feature) = forked();
    let mut live = reader
        .live(PartsByName, Pace::immediate())
        .unwrap()
        .fold(Part::X);
    live.poll().unwrap();
    assert_eq!(live.folded().unwrap().sum, 5);
    deny_rows_on(&home, &reader, feature);
    reader.branches().switch(feature).unwrap();
    live.poll().unwrap();
    let folded = live.folded().unwrap();
    assert_eq!(
        (folded.count, folded.sum),
        (0, 0),
        "the rows the branch denies leave the fold"
    );
}

#[test]
fn a_switch_to_a_branch_lacking_the_edge_that_disclosed_a_row_empties_the_live_fold() {
    let (home, editor, reader, (first, second, doc)) = drive();
    let fork = fork_without_the_edge(&home, (&editor, &reader), (first, second, doc));
    let mut live = reader
        .live(Docs, Pace::immediate())
        .unwrap()
        .fold(Doc::SIZE);
    live.poll().unwrap();
    assert_eq!(live.folded().unwrap().sum, 7);
    reader.branches().switch(fork).unwrap();
    live.poll().unwrap();
    let folded = live.folded().unwrap();
    assert_eq!(
        (folded.count, folded.sum),
        (0, 0),
        "the doc is filed outside the reader's folder on the fork"
    );
}

/// A fork of the drive's `MAIN` on which `doc` is filed in `second`, not
/// in the `first` folder that discloses it to the reader, who may enter
/// the fork.
fn fork_without_the_edge(
    home: &Home<Drive>,
    (editor, reader): (&Session<Drive>, &Session<Drive>),
    (first, second, doc): (EntityRef<Folder>, EntityRef<Folder>, EntityRef<Doc>),
) -> BranchId {
    let fork = editor.branches().create("fork").unwrap();
    editor.branches().switch(fork).unwrap();
    refile(editor, doc, (first, second));
    let entrant = ("reader@fork", reader.principal());
    grant(home, entrant, &[], GrantTarget::Branch(fork));
    fork
}

/// What the reader of a drive observes switching to a fork on which its
/// doc left the reader's folder, and, when `relabels`, was also resized
/// there out of the reader's sight: the change stream's frame, and the
/// count and sum the live fold folds.
fn observed_across_the_switch(relabels: bool) -> (Frame<u64, Vec<RowChange>>, (u64, i64)) {
    let (home, editor, reader, filed) = drive();
    let fork = fork_without_the_edge(&home, (&editor, &reader), filed);
    if relabels {
        editor
            .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.set(filed.2, Doc::SIZE, 9)
            })
            .and_then(Acted::executed)
            .unwrap();
    }
    let mut stream = reader.changes().unwrap();
    let mut live = reader
        .live(Docs, Pace::immediate())
        .unwrap()
        .fold(Doc::SIZE);
    live.poll().unwrap();
    reader.branches().switch(fork).unwrap();
    live.poll().unwrap();
    let folded = live.folded().unwrap();
    (stream.poll().unwrap(), (folded.count, folded.sum))
}

#[test]
fn a_hidden_edit_on_the_branch_switched_to_never_moves_what_the_reader_observes() {
    assert_eq!(
        observed_across_the_switch(true),
        observed_across_the_switch(false),
        "the fork resized the doc only where the reader cannot see it"
    );
}
