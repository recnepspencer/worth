//! Every commit the front door lands is journaled inside the commit
//! itself — batches, merges, cherry-picks, reverts and adopted gestures —
//! and disclosed per reader: the actor only to a reader of sensitive
//! fields, and nothing to a principal who may not read the branch.

use worth_query_host::{
    CommitId, DisclosedField, ReadAccess, Resolutions, Session, TransactionKind, Value, MAIN,
};

use super::fixture::{editor_home, part, principal, Cad, Part, EDITOR, VIEWER};

fn kind_of(session: &Session<Cad>, commit: CommitId) -> TransactionKind {
    (session.commit_info(commit).unwrap())
        .unwrap_or_else(|| panic!("commit {commit:?} is journaled"))
        .kind()
}

#[test]
fn merges_cherry_picks_reverts_and_adopted_gestures_are_journaled() {
    let (home, editor) = editor_home();
    let merging = [EDITOR, &[worth_query_host::Ability::Merge]].concat();
    let merger = home.session(principal(&home, "merger", &merging)).unwrap();
    let (bolt, _) = editor
        .batch()
        .unwrap()
        .run(|w| w.insert(part("bolt", 0, 0)))
        .unwrap();
    let feature = editor.branches().create("feature").unwrap();
    editor.branches().switch(feature).unwrap();
    let (_, on_feature) = editor
        .batch()
        .unwrap()
        .run(|w| w.set(bolt, Part::X, 5))
        .unwrap();
    editor.branches().switch(MAIN).unwrap();
    editor
        .batch()
        .unwrap()
        .run(|w| w.set(bolt, Part::Y, 6))
        .unwrap();
    let merged = (merger.branches())
        .merge_branch(feature, &Resolutions::new(), None, None)
        .unwrap();
    let merge = merged.commit().unwrap();
    assert_eq!(kind_of(&editor, merge), TransactionKind::Merge);
    assert_eq!(
        editor.commit_info(merge).unwrap().unwrap().parents().len(),
        2
    );
    let reverted = editor.branches().revert_commit(merge).unwrap();
    let revert = reverted.commit().unwrap();
    assert_eq!(kind_of(&editor, revert), TransactionKind::Revert);
    let picked = editor
        .branches()
        .cherry_pick(on_feature.commit().unwrap())
        .unwrap();
    assert_eq!(
        kind_of(&editor, picked.commit().unwrap()),
        TransactionKind::CherryPick
    );
    let gesture = editor.begin_gesture().unwrap();
    gesture.batch().run(|w| w.set(bolt, Part::X, 9)).unwrap();
    let adopted = gesture.adopt().unwrap();
    assert_eq!(
        kind_of(&editor, adopted.commit().unwrap()),
        TransactionKind::GestureAdopt
    );
}

#[test]
fn the_actor_is_withheld_from_a_reader_without_read_sensitive() {
    let (home, editor) = editor_home();
    let (_, committed) = editor
        .batch()
        .unwrap()
        .summary("add bolt")
        .run(|w| w.insert(part("bolt", 0, 0)))
        .unwrap();
    let commit = committed.commit().unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let seen = viewer.commit_info(commit).unwrap().unwrap();
    assert_eq!(seen.actor(), &DisclosedField::Withheld);
    assert_eq!(
        seen.summary(),
        &DisclosedField::Value(Value::Text("add bolt".into()))
    );
    let full = editor.commit_info(commit).unwrap().unwrap();
    assert_eq!(
        full.actor(),
        &DisclosedField::Value(Value::Entity(editor.principal()))
    );
}

#[test]
fn a_principal_who_may_not_read_the_branch_learns_nothing_of_its_commits() {
    let (home, editor) = editor_home();
    let (_, committed) = editor
        .batch()
        .unwrap()
        .run(|w| w.insert(part("bolt", 0, 0)))
        .unwrap();
    let stranger = home
        .session(home.governance().register_principal(b"stranger").unwrap())
        .unwrap();
    let commit = committed.commit().unwrap();
    assert!(stranger.commit_info(commit).unwrap().is_none());
    assert!(editor.pin().unwrap().commit() == commit);
}
