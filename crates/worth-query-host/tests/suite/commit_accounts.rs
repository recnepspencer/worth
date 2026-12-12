//! Every commit the front door lands carries its account inside the
//! commit itself — batches, merges, cherry-picks, reverts and adopted
//! gestures — and is disclosed per reader: the actor only to a reader of
//! sensitive fields, and nothing to a principal who may not read the
//! branch.

use worth_query_host::{
    Acted, CommitId, DisclosedField, Resolutions, Run, Session, TransactionKind, Value, MAIN,
};

use super::fixture::{editor_home, part, principal, Cad, Edit, Part, EDITOR, VIEWER};

fn kind_of(session: &Session<Cad>, commit: CommitId) -> TransactionKind {
    (session.commit_info(commit).unwrap())
        .unwrap_or_else(|| panic!("commit {commit:?} is journaled"))
        .kind()
}

#[test]
fn merges_cherry_picks_reverts_and_adopted_gestures_carry_their_account() {
    let (home, editor) = editor_home();
    let merging = [EDITOR, &[worth_query_host::Ability::Merge]].concat();
    let merger = home.session(principal(&home, "merger", &merging)).unwrap();
    let (bolt, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    let feature = editor.branches().create("feature").unwrap();
    editor.branches().switch(feature).unwrap();
    let (_, on_feature) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(bolt, Part::X, 5)
        })
        .and_then(Acted::executed)
        .unwrap();
    editor.branches().switch(MAIN).unwrap();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(bolt, Part::Y, 6)
        })
        .and_then(Acted::executed)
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
    gesture
        .act::<Edit, _>(Run::Fresh, gesture.principal(), None, |w| {
            w.set(bolt, Part::X, 9)
        })
        .and_then(Acted::executed)
        .unwrap();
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
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.summary("add bolt");
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    let commit = committed.commit().unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let seen = viewer.commit_info(commit).unwrap().unwrap();
    assert_eq!(seen.actor(), &DisclosedField::Withheld);
    assert_eq!(seen.summary(), "add bolt");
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
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    let stranger = home
        .session(home.governance().register_principal(b"stranger").unwrap())
        .unwrap();
    let commit = committed.commit().unwrap();
    assert!(stranger.commit_info(commit).unwrap().is_none());
    assert!(editor.pin().unwrap().commit() == commit);
}

#[test]
fn a_failing_due_listener_cannot_mask_a_landed_action() {
    let (home, editor) = editor_home();
    let _listener = home.on_due_work(|| panic!("subscriber failed")).unwrap();
    let (_, committed) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(committed.stamp().seq().get(), committed.lsn());
    assert!(editor
        .commit_info(committed.commit().unwrap())
        .unwrap()
        .is_some());
}

#[test]
fn publication_evidence_is_consumable_but_cannot_be_issued_by_callers() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/suite/ui/consume_publication.rs");
    cases.compile_fail("tests/suite/ui/forge_publication.rs");
    cases.compile_fail("tests/suite/ui/bypass_home_writer.rs");
}
