//! Every commit the front door lands carries its account inside the
//! commit itself — batches, merges, cherry-picks, reverts and adopted
//! gestures — and is disclosed per reader: the actor only to a reader of
//! sensitive fields, and nothing to a principal who may not read the
//! branch.

use worth_query_decl::lowering::DisclosedField;
use worth_query_decl::lowering::Value;
use worth_query_host::{Acted, CommitId, Run, Session, SnapshotRead, MAIN};
use worth_query_ops::TransactionKind;
use worth_query_ops::{OpsCommittedExt, OpsSessionExt};

use super::fixture::{editor_home, part, principal, Cad, Edit, Part, EDITOR, VIEWER};

fn kind_of(session: &Session<Cad>, commit: CommitId) -> TransactionKind {
    (session.commit_info(commit).unwrap())
        .unwrap_or_else(|| panic!("commit {commit:?} is journaled"))
        .kind()
}

#[test]
fn merges_cherry_picks_reverts_and_adopted_gestures_carry_their_account() {
    let (home, editor) = editor_home();
    let merging = [EDITOR, &[worth_query_decl::Ability::Merge]].concat();
    let merger = home.session(principal(&home, "merger", &merging)).unwrap();
    let (bolt, _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    let feature = editor.branches().create("feature").unwrap();
    editor.branches().switch(feature).unwrap();
    let (_, on_feature) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.set(bolt, Part::X, 5)
        })
        .and_then(Acted::executed)
        .unwrap();
    editor.branches().switch(MAIN).unwrap();
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.set(bolt, Part::Y, 6)
        })
        .and_then(Acted::executed)
        .unwrap();
    let merged = (merger.branches())
        .merge_branch(feature, None, None)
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
        .act(
            Run::fresh(gesture.pin().unwrap().principal(), Edit {}),
            |w, _| w.set(bolt, Part::X, 9),
        )
        .and_then(Acted::executed)
        .unwrap();
    let adopted = gesture.adopt(None).unwrap();
    assert_eq!(
        kind_of(&editor, adopted.commit().unwrap()),
        TransactionKind::GestureAdopt
    );
}

#[test]
fn the_actor_is_withheld_from_a_reader_without_read_sensitive() {
    let (home, editor) = editor_home();
    let (hidden, committed) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.summary("add bolt");
            w.in_scope(super::fixture::EDITED_ELSEWHERE[0])
                .insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    let commit = committed.commit().unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    assert!(!viewer.pin().unwrap().exists(hidden).unwrap());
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
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    let stranger = home
        .session(
            home.govern(|tx| tx.set_principal(b"stranger", true))
                .unwrap()
                .0,
        )
        .unwrap();
    let commit = committed.commit().unwrap();
    assert!(stranger.commit_info(commit).unwrap().is_none());
    assert!(editor.pin().unwrap().commit() == commit);
}

#[test]
fn a_failing_due_listener_cannot_mask_a_landed_action() {
    let (home, editor) = editor_home();
    let _listener = worth_query_ops::OpsHome::new(&home)
        .home_work(|| panic!("subscriber failed"))
        .unwrap();
    let (_, committed) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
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
fn concurrent_revocation_after_install_withholds_the_reply_without_reexecution() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use worth_query_host::{Error, RunKey};

    for run in [
        None,
        Some(RunKey::unbounded([42; 32]).with_request([19; 32])),
    ] {
        let (home, editor) = editor_home();
        let reader = home.session(principal(&home, "witness", EDITOR)).unwrap();
        let actor = editor.principal();
        let (id, _) = editor
            .act(Run::fresh(actor, Edit {}), |w, _| {
                w.insert(part("bolt", 0, 0))
            })
            .and_then(Acted::executed)
            .unwrap();
        let once = Arc::new(AtomicBool::new(true));
        let other = home.clone();
        let _listener = worth_query_ops::OpsHome::new(&home)
            .home_work(move || {
                if once.swap(false, Ordering::SeqCst) {
                    let target = other.clone();
                    std::thread::spawn(move || {
                        worth_query_ops::OpsHome::new(&target)
                            .governance()
                            .deactivate_principal(actor)
                    })
                    .join()
                    .unwrap()
                    .unwrap();
                }
            })
            .unwrap();
        let mut attempts = 0;
        let answer = editor
            .try_act::<_, _, Error>(
                {
                    let request = Run::fresh(actor, Edit {});
                    match run {
                        Some(key) => request.with_request_key(key),
                        None => request,
                    }
                },
                |w, _| {
                    attempts += 1;
                    w.set(id, Part::X, 27)?;
                    Ok(w.get_row(id)?.unwrap().x)
                },
            )
            .unwrap();
        assert_eq!(attempts, 1);
        assert!(matches!(answer, Acted::Withheld));
        assert!(matches!(answer.executed(), Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
        assert_eq!(reader.pin().unwrap().view(id).unwrap().x, 27);
    }
}

#[test]
fn removing_ones_own_disclosure_edge_withholds_the_value_but_keeps_the_edit() {
    use super::{
        fixture::{grant, Doc, Docs, DriveEdit, FiledIn, SCOPE},
        posture_isolation::drive,
    };
    use worth_query_decl::Ability;
    use worth_query_host::GrantTarget;
    enum Read {
        Row,
        Query,
        Ordered,
    }
    for read in [Read::Row, Read::Query, Read::Ordered] {
        let (home, editor, reader, (first, _, doc)) = drive();
        let who = reader.principal();
        grant(
            &home,
            ("write", who),
            &[Ability::Write],
            GrantTarget::Scope(SCOPE),
        );
        grant(
            &home,
            ("commit", who),
            &[Ability::Write],
            GrantTarget::Branch(MAIN),
        );
        let answer = reader
            .act(Run::fresh(who, DriveEdit {}), |w, _| {
                let size = match read {
                    Read::Row => w.get_row(doc)?.unwrap().size,
                    Read::Query => {
                        let page = w.query(Docs)?;
                        i64::try_from(page.rows().len()).unwrap()
                    }
                    Read::Ordered => {
                        let value = std::cell::Cell::new(None);
                        w.edit_ordered(
                            &[doc],
                            |view, &id| view.read_field(id, Doc::SIZE),
                            |_, size| {
                                value.set(size);
                                Ok(())
                            },
                        )?;
                        value.get().unwrap()
                    }
                };
                w.unrelate::<FiledIn>(doc, first)?;
                Ok(size)
            })
            .unwrap();
        assert!(matches!(answer, Acted::Withheld));
        assert!(!reader.pin().unwrap().exists(doc).unwrap());
        assert!(editor.pin().unwrap().exists(doc).unwrap());
    }
}

mod release;
