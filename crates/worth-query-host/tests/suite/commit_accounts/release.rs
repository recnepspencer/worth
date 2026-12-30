//! Relation changes invalidate a cached decision, but only lost rights withhold a reply.
use super::super::{
    bookmark_races::race_clock,
    fixture::{config_at, grant, Doc, Docs, Drive, DriveEdit, FiledIn, SeenSize, SCOPE},
    posture_isolation::{drive, drive_on, refile},
};
use crate::suite::one_job::{DemandOnce, PersistOnce};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use worth_query_host::{
    Ability, Acted, Confined, Grant, GrantTarget, Reading, Rights, Run, RunKey, Work, MAIN,
};

#[test]
fn fresh_blind_write_needs_commit_without_branch_entry() {
    let (home, _, _, _) = drive();
    let gov = home.governance();
    let who = gov.register_principal(b"submitter").unwrap();
    grant(
        &home,
        ("submission", who),
        &[Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    gov.grant(&Grant::allow(
        gov.grant_id(b"commit only"),
        who,
        Rights::of(&[Ability::Commit]),
        GrantTarget::Branch(MAIN),
    ))
    .unwrap();
    let session = home.session(who).unwrap();
    assert!(session.pin().is_err());
    session
        .act::<DriveEdit, _>(Run::Fresh, who, None, |w| w.insert(Doc { size: 1 }))
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn query_and_ordered_reads_survive_an_authority_neutral_edge() {
    for run in [
        Run::Fresh,
        Run::Keyed {
            key: RunKey::unbounded([17; 32]),
            request: [4; 32],
        },
    ] {
        let (_, editor, _, (_, second, doc)) = drive();
        let (count, _) = editor
            .act::<DriveEdit, _>(run, editor.principal(), None, |w| {
                let count = w.query(Docs)?.rows().len();
                w.edit_ordered(
                    &[doc],
                    |read, &id| read.field(id, Doc::SIZE),
                    |stage, size| stage.set(doc, Doc::SIZE, size.unwrap() + 1),
                )?;
                w.relate::<FiledIn>(doc, second)?;
                Ok(count)
            })
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(count, 1);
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
    let _listener = home
        .home_work(move || {
            if once.swap(false, Ordering::SeqCst) {
                let writer = other.clone();
                std::thread::spawn(move || {
                    writer
                        .act::<DriveEdit, _>(Run::Fresh, writer.principal(), None, |w| {
                            let hidden = w.insert(Doc { size: 3 })?;
                            w.relate::<FiledIn>(hidden, second)
                        })
                        .and_then(Acted::executed)
                        .unwrap();
                })
                .join()
                .unwrap();
                second_reply.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
    let (size, _) = editor
        .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
            let size = w.row(doc)?.size;
            w.relate::<FiledIn>(doc, second)?;
            Ok(size)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(!first.load(Ordering::SeqCst));
    assert!(executed.load(Ordering::SeqCst));
    assert_eq!(size, 7);
}

#[test]
fn another_principals_hidden_edge_cannot_change_a_read_handoff() {
    for add_edge in [false, true] {
        let clock = race_clock();
        let (_, editor, reader, (_, second, doc)) = drive_on(config_at(clock.clone()));
        let commit = reader.pin().unwrap().commit();
        clock.arm(1, move || {
            editor
                .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
                    let hidden = w.insert(Doc { size: 1 })?;
                    if add_edge {
                        w.relate::<FiledIn>(hidden, second)?;
                    }
                    Ok(())
                })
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
            let (home, editor, reader, (_, second, doc)) = drive();
            let pin = reader.pin().unwrap();
            let key = Reading::whole_tables(b"visible size");
            let mut after_edit = None;
            let produce = |reads: &Confined<'_, Drive>, _: &Work| {
                let size = reads.row(doc)?.size;
                editor
                    .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
                        let hidden = w.insert(Doc { size: 1 })?;
                        if add_edge {
                            w.relate::<FiledIn>(hidden, second)?;
                        }
                        Ok(())
                    })
                    .and_then(Acted::executed)?;
                after_edit = Some(home.media_counters());
                assert_eq!(reads.row(doc)?.size, size);
                Ok(size)
            };
            let result = if persist {
                home.save::<SeenSize>(&pin, key, produce)
            } else {
                pin.ask_once::<SeenSize>(key, produce)
            };
            assert_eq!(result.unwrap(), 7);
            assert_eq!(pin.rows_projected(), 2);
            assert_eq!(home.memo_stats().unwrap().resident, usize::from(!add_edge));
            let writes = home.media_counters().since(&after_edit.unwrap()).writes;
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
            editor
                .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
                    let hidden = w.insert(Doc { size: 1 })?;
                    if add_edge {
                        w.relate::<FiledIn>(hidden, second)?;
                    }
                    Ok(())
                })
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
        let size = || {
            let key = Reading::whole_tables(b"size");
            let produce =
                |r: &Confined<'_, Drive>, _: &Work| Ok(r.get(doc)?.map_or(-1, |d| d.size));
            if persist {
                home.save::<SeenSize>(&pin, key, produce)
            } else {
                pin.ask_once::<SeenSize>(key, produce)
            }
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
    let (home, editor, reader, (first, second, doc)) = drive();
    let pin = reader.pin().unwrap();
    let result = pin.ask_once::<SeenSize>(Reading::whole_tables(b"before refile"), |reads, _| {
        let size = reads.row(doc)?.size;
        refile(&editor, doc, (first, second));
        assert!(!reads.exists(doc)?);
        Ok(size)
    });
    assert!(matches!(
        result,
        Err(worth_query_host::Error::ReleaseUnavailable)
    ));
    assert_eq!(home.memo_stats().unwrap().resident, 0);
}
