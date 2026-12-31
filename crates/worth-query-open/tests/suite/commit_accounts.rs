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

use super::fixture::{
    config, editor_home, open_on_with_hooks, principal, text, Cad, CadHooks, CadOp, CadOps,
    EditCad, EDITOR, VIEWER,
};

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
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let feature = editor.branches().create("feature").unwrap();
    editor.branches().switch(feature).unwrap();
    let (_, on_feature) = editor
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: bolt,
            x: 5,
        }))
        .and_then(Acted::executed)
        .unwrap();
    editor.branches().switch(MAIN).unwrap();
    editor
        .act(Run::fresh(crate::suite::fixture::SetPartY {
            part: bolt,
            y: 6,
        }))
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
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: bolt,
            x: 9,
        }))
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
    let (out, committed) = editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::SetSummary {
                        text: text("add bolt"),
                    },
                    CadOp::InsertPart {
                        scope: Some(super::fixture::EDITED_ELSEWHERE[0].get()),
                        name: text("bolt"),
                        x: 0,
                        y: 0,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let hidden = out.parts[0];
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
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 0,
        }))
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
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 0,
        }))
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
    use worth_query_host::RunKey;
    use worth_query_open::{RamDisk, RamMedia};

    for run in [
        None,
        Some(RunKey::unbounded([42; 32]).with_request([19; 32])),
    ] {
        let hooks = CadHooks::default();
        let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let reader = home.session(principal(&home, "witness", EDITOR)).unwrap();
        let actor = editor.principal();
        let (id, _) = editor
            .act(Run::fresh(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("bolt"),
                x: 0,
                y: 0,
            }))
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
        hooks.apply_batch_calls.store(0, Ordering::SeqCst);
        let request = Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::SetPartX { part: id, x: 27 },
                    CadOp::ReadPartX { part: id },
                ],
            },
        });
        let answer = editor
            .act(match run {
                Some(key) => request.with_request_key(key),
                None => request,
            })
            .unwrap();
        assert_eq!(hooks.apply_batch_calls.load(Ordering::SeqCst), 1);
        assert!(matches!(answer, Acted::Withheld));
        assert!(matches!(answer.executed(), Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
        assert_eq!(reader.pin().unwrap().view(id).unwrap().x, 27);
    }
}

#[test]
fn removing_ones_own_disclosure_edge_withholds_the_value_but_keeps_the_edit() {
    use super::{
        fixture::{grant, DriveEdit, DriveOp, DriveOps, SCOPE},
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
        let read_op = match read {
            Read::Row => DriveOp::ReadDocRow { doc },
            Read::Query => DriveOp::CountDocs,
            Read::Ordered => DriveOp::OrderedReadDocSize { doc },
        };
        let answer = reader
            .act(Run::fresh(DriveEdit {
                batch: DriveOps {
                    ops: vec![read_op, DriveOp::UnfileDoc { doc, folder: first }],
                },
            }))
            .unwrap();
        assert!(matches!(answer, Acted::Withheld));
        assert!(!reader.pin().unwrap().exists(doc).unwrap());
        assert!(editor.pin().unwrap().exists(doc).unwrap());
    }
}

mod release;
