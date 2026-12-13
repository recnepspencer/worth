//! Relation changes invalidate a cached decision, but only lost rights withhold a reply.
use super::super::{
    bookmark_races::race_clock,
    fixture::{config_at, grant, Doc, Docs, DriveEdit, FiledIn, SCOPE},
    posture_isolation::{drive, drive_on},
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use worth_query_host::{Ability, Acted, Grant, GrantTarget, Rights, Run, RunKey, MAIN};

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
        .on_due_work(move || {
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
        super::super::posture_isolation::refile(&editor, doc, (first, second));
    });
    assert!(pin.query(Docs).unwrap().rows().is_empty());
    assert!(clock.ran());
}
