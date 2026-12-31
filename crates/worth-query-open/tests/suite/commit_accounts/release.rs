//! Relation changes invalidate a cached decision, but only lost rights withhold a reply.
use super::super::{
    bookmark_races::race_clock,
    fixture::{
        config_at, drive_home, grant, Doc, Docs, DriveEdit, DriveOp, DriveOps, Interlude, SeenSize,
        SCOPE,
    },
    posture_isolation::{drive, drive_in, drive_on, refile},
};
use crate::suite::one_job::{AskOnce, SaveOnce};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use worth_query_decl::{Ability, Rights};
use worth_query_host::{Acted, Grant, GrantTarget, Run, RunKey, SnapshotRead, MAIN};
use worth_query_ops::OpsSessionExt;
use worth_query_ops::PinnedSnapshotOpsExt;

#[test]
fn fresh_blind_write_needs_commit_without_branch_entry() {
    let (home, _, _, _) = drive();
    let who = home
        .govern(|tx| tx.set_principal(b"submitter", true))
        .unwrap()
        .0;
    grant(
        &home,
        ("submission", who),
        &[Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"commit only"),
            who,
            Rights::of(&[Ability::Commit]),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
    let session = home.session(who).unwrap();
    assert!(session.pin().is_err());
    session
        .act(Run::fresh(crate::suite::fixture::InsertDoc { size: 1 }))
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn query_and_ordered_reads_survive_an_authority_neutral_edge() {
    for run in [
        None,
        Some(RunKey::unbounded([17; 32]).with_request([4; 32])),
    ] {
        let (_, editor, _, (_, second, doc)) = drive();
        let (out, _) = editor
            .act({
                let request = Run::fresh(DriveEdit {
                    batch: DriveOps {
                        ops: vec![
                            DriveOp::CountDocs,
                            DriveOp::OrderedIncrementDoc { doc },
                            DriveOp::FileDoc {
                                doc,
                                folder: second,
                            },
                        ],
                    },
                });
                match run {
                    Some(key) => request.with_request_key(key),
                    None => request,
                }
            })
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(out.read_value, Some(1));
        assert_eq!(editor.pin().unwrap().view(doc).unwrap().size, 8);
    }
}

#[test]
fn a_second_installed_edge_cannot_withhold_the_first_writers_reply() {
    let (home, editor, _, (_, second, doc)) = drive();
    let other = Arc::new(home.session(editor.principal()).unwrap());
    let first = Arc::new(AtomicBool::new(true));
    let once = first.clone();
    let executed = Arc::new(AtomicBool::new(false));
    let second_reply = executed.clone();
    let _listener = worth_query_ops::OpsHome::new(&home)
        .home_work(move || {
            if once.swap(false, Ordering::SeqCst) {
                let writer = other.clone();
                std::thread::spawn(move || {
                    writer
                        .act(Run::fresh(DriveEdit {
                            batch: DriveOps {
                                ops: vec![DriveOp::InsertFiledDoc {
                                    scope: None,
                                    folder: second,
                                    size: 3,
                                }],
                            },
                        }))
                        .and_then(Acted::executed)
                        .unwrap();
                })
                .join()
                .unwrap();
                second_reply.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
    let (out, _) = editor
        .act(Run::fresh(DriveEdit {
            batch: DriveOps {
                ops: vec![
                    DriveOp::ReadDocRow { doc },
                    DriveOp::FileDoc {
                        doc,
                        folder: second,
                    },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert!(!first.load(Ordering::SeqCst));
    assert!(executed.load(Ordering::SeqCst));
    assert_eq!(out.read_value, Some(7));
}

#[test]
fn another_principals_hidden_edge_cannot_change_a_read_handoff() {
    for add_edge in [false, true] {
        let clock = race_clock();
        let (_, editor, reader, (_, second, doc)) = drive_on(config_at(clock.clone()));
        let commit = reader.pin().unwrap().commit();
        clock.arm(1, move || {
            let op = if add_edge {
                DriveOp::InsertFiledDoc {
                    scope: None,
                    folder: second,
                    size: 1,
                }
            } else {
                DriveOp::InsertDoc {
                    scope: None,
                    size: 1,
                }
            };
            editor
                .act(Run::fresh(DriveEdit {
                    batch: DriveOps { ops: vec![op] },
                }))
                .and_then(Acted::executed)
                .unwrap();
        });
        assert!(reader.commit_info(commit).unwrap().is_none());
        assert!(clock.ran());
        assert_eq!(reader.pin().unwrap().view(doc).unwrap().size, 7);
        assert_eq!(reader.pin().unwrap().query(Docs).unwrap().rows().len(), 1);
    }
}

#[test]
fn a_pinned_query_redecides_a_row_revoked_during_handoff() {
    let clock = race_clock();
    let (_, editor, reader, (first, second, doc)) = drive_on(config_at(clock.clone()));
    let pin = reader.pin().unwrap();
    assert_eq!(pin.query(Docs).unwrap().rows().len(), 1);
    clock.arm(1, move || {
        refile(&editor, doc, (first, second));
    });
    assert!(pin.query(Docs).unwrap().rows().is_empty());
    assert!(clock.ran());
}

mod partition;

#[test]
fn hidden_edges_do_not_change_a_produced_answer_or_publish_a_stale_key() {
    for persist in [false, true] {
        for add_edge in [false, true] {
            let hold = Interlude::default();
            let held = hold.clone();
            let home = drive_home(move |reads, doc| {
                let size = reads.row(*doc)?.size;
                held.pause();
                assert_eq!(reads.row(*doc)?.size, size);
                Ok(size)
            });
            let (home, editor, reader, (_, second, doc)) = drive_in(home);
            let pin = reader.pin().unwrap();
            let mut after_edit = None;
            let ask = || match persist {
                true => home.save::<SeenSize>(&pin, doc),
                false => pin.once::<SeenSize>(doc),
            };
            let result = hold.during(ask, || {
                let op = if add_edge {
                    DriveOp::InsertFiledDoc {
                        scope: None,
                        folder: second,
                        size: 1,
                    }
                } else {
                    DriveOp::InsertDoc {
                        scope: None,
                        size: 1,
                    }
                };
                editor
                    .act(Run::fresh(DriveEdit {
                        batch: DriveOps { ops: vec![op] },
                    }))
                    .and_then(Acted::executed)
                    .unwrap();
                after_edit = Some(worth_query_ops::OpsHome::new(&home).media_counters());
            });
            assert_eq!(result.unwrap(), 7);
            assert_eq!(pin.rows_projected(), 2);
            assert_eq!(
                worth_query_ops::OpsHome::new(&home)
                    .memo_stats()
                    .unwrap()
                    .resident,
                usize::from(!add_edge)
            );
            let writes = worth_query_ops::OpsHome::new(&home)
                .media_counters()
                .since(&after_edit.unwrap())
                .writes;
            assert_eq!(writes > 0, persist && !add_edge);
        }
    }
}

#[test]
fn a_hidden_edge_during_history_does_not_stale_the_selected_revision() {
    use super::super::fixture::VIEWER;
    for add_edge in [false, true] {
        let clock = race_clock();
        let (home, editor, reader, (_, second, doc)) = drive_on(config_at(clock.clone()));
        grant(
            &home,
            ("accounts", reader.principal()),
            VIEWER,
            GrantTarget::Branch(MAIN),
        );
        let pin = reader.pin().unwrap();
        clock.arm(1, move || {
            let op = if add_edge {
                DriveOp::InsertFiledDoc {
                    scope: None,
                    folder: second,
                    size: 1,
                }
            } else {
                DriveOp::InsertDoc {
                    scope: None,
                    size: 1,
                }
            };
            editor
                .act(Run::fresh(DriveEdit {
                    batch: DriveOps { ops: vec![op] },
                }))
                .and_then(Acted::executed)
                .unwrap();
        });
        let changes = pin.why_changed(doc, Doc::SIZE, 1).unwrap();
        assert!(clock.ran());
        assert_eq!(changes.len(), 1);
        assert_eq!(
            (changes[0].commit, changes[0].after),
            (pin.commit(), Some(7))
        );
    }
}

#[test]
fn a_hit_revoked_at_handoff_recomputes_under_the_new_rights() {
    for persist in [false, true] {
        let clock = race_clock();
        let (home, editor, reader, (first, second, doc)) = drive_on(config_at(clock.clone()));
        let pin = reader.pin().unwrap();
        let size = || match persist {
            true => home.save::<SeenSize>(&pin, doc),
            false => pin.once::<SeenSize>(doc),
        };
        assert_eq!(size().unwrap(), 7);
        // After selecting the key and checking the hit, race its final release.
        clock.arm(3, move || refile(&editor, doc, (first, second)));
        assert_eq!(size().unwrap(), -1);
        assert!(clock.ran());
    }
}

#[test]
fn a_later_confined_read_cannot_erase_evidence_of_a_revoked_row() {
    let hold = Interlude::default();
    let held = hold.clone();
    let home = drive_home(move |reads, doc| {
        let size = reads.row(*doc)?.size;
        held.pause();
        assert!(!reads.exists(*doc)?);
        Ok(size)
    });
    let (home, editor, reader, (first, second, doc)) = drive_in(home);
    let pin = reader.pin().unwrap();
    let result = hold.during(
        || pin.once::<SeenSize>(doc),
        || refile(&editor, doc, (first, second)),
    );
    assert!(matches!(
        result,
        Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
}
