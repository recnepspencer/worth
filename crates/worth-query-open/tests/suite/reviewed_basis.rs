//! A reviewed action can publish once at its exact basis. After that,
//! only current authority and the keyed request decide a replay.

use worth_query_ops::OpsCommittedExt;
use worth_query_ops::OpsSessionExt;
mod recovery;

use crate::suite::fixture::cad;
use worth_query_decl::Ability;
use worth_query_host::{
    Acted, Error, GrantTarget, HomeId, ReviewedHead, Run, RunKey, Session, SnapshotRead, Stamp,
    MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

use super::effects_and_schedules::{intent, ops, ticket, ReviewEdit, ReviewNotify, Ticket};
use super::fixture::{
    clock, config, editor_home, grant, issuer, open_on, part, principal, ApplyBatch, Cad, Edit,
    Invoice, Part, EDITOR, VIEWER,
};

fn key() -> RunKey {
    RunKey::unbounded([17; 32]).with_request([29; 32])
}

fn keyed() -> Option<worth_query_host::RunKey> {
    Some(RunKey::unbounded([17; 32]).with_request([29; 32]))
}

fn replay(session: &Session<Cad>, basis: &ReviewedHead, original: Stamp) {
    replay_as(session, basis, session.principal(), original);
}

fn replay_as(
    session: &Session<Cad>,
    basis: &ReviewedHead,
    subject: worth_query_decl::EntityId,
    original: Stamp,
) {
    let retried = session.try_act::<_, _, Error>(
        worth_query_host::Run::reviewed(basis, key(), subject, ApplyBatch {}),
        |_, _| -> Result<(), Error> { panic!("a replay must not run the reviewed edit") },
    );
    assert!(
        matches!(retried, Ok(Acted::Replayed { stamp, .. }) if stamp == original),
        "{retried:?}"
    );
}

#[test]
fn the_original_wal_stamp_survives_undo_divergence_and_cold_recovery() {
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let (who, token, original, row, divergent) = {
            let (home, opened) = cad(worth_query_open::HomeBuilder::<Cad>::new(
                RamMedia::new(&disk),
                config(),
            ))
            .open()
            .unwrap();
            let who = principal(&home, "editor", EDITOR);
            let session = home.session(who).unwrap();
            let shown = session.durable_shown().unwrap();
            let token = shown.review_token().unwrap();
            let basis = *shown.head();
            let (row, committed) = session
                .try_act::<_, _, Error>(
                    worth_query_host::Run::reviewed(&basis, key(), who, ApplyBatch {}),
                    |w, _| w.insert(part("reviewed", 1, 2)),
                )
                .and_then(Acted::executed)
                .unwrap();
            let original = committed.stamp();
            assert_ne!(original, Stamp::ZERO);
            assert_eq!(original.epoch().get(), opened.epoch);
            assert_eq!(original.seq().get(), committed.lsn());
            replay(&session, &basis, original);
            session
                .history()
                .undo(&session.branch_head().unwrap())
                .unwrap();
            assert!(!session.pin().unwrap().exists(row).unwrap());
            replay(&session, &basis, original);
            let (divergent, later) = session
                .act(Run::fresh(who, Edit {}), |w, _| {
                    w.insert(part("different", 3, 4))
                })
                .and_then(Acted::executed)
                .unwrap();
            assert!(later.stamp() > original);
            replay(&session, &basis, original);
            if checkpoint {
                worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            }
            (who, token, original, row, divergent)
        };
        disk.crash();
        let (home, opened) = cad(worth_query_open::HomeBuilder::<Cad>::new(
            RamMedia::new(&disk),
            config(),
        ))
        .open()
        .unwrap();
        assert_eq!(opened.from_checkpoint, checkpoint);
        assert!(opened.epoch > original.epoch().get());
        let session = home.session(who).unwrap();
        let basis = session.decode_reviewed_head(&token).unwrap();
        replay(&session, &basis, original);
        let view = session.pin().unwrap();
        assert!(!view.exists(row).unwrap());
        assert!(view.exists(divergent).unwrap());
    }
}

#[test]
fn an_empty_fresh_action_has_no_publication_stamp_but_a_keyed_receipt_does() {
    let (_home, session) = editor_home();
    let basis = *session.durable_shown().unwrap().head();
    let fresh = session
        .act(Run::fresh(session.principal(), Edit {}), |_, _| Ok(()))
        .and_then(Acted::executed)
        .unwrap()
        .1;
    assert_eq!(fresh.stamp(), Stamp::ZERO);
    let receipt = session
        .act(
            worth_query_host::Run::reviewed(&basis, key(), session.principal(), ApplyBatch {}),
            |_, _| Ok(()),
        )
        .and_then(Acted::executed)
        .unwrap()
        .1;
    assert!(receipt.commit().is_none());
    assert_ne!(receipt.stamp(), Stamp::ZERO);
    replay(&session, &basis, receipt.stamp());
}

#[test]
fn returning_to_the_same_commit_cannot_revive_a_review_or_consume_its_key() {
    let (_home, session) = editor_home();
    let who = session.principal();
    let (row, _) = session
        .act(Run::fresh(who, Edit {}), |w, _| {
            w.insert(part("review", 1, 2))
        })
        .and_then(Acted::executed)
        .unwrap();
    let basis = *session.durable_shown().unwrap().head();
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    session
        .history()
        .redo(&session.branch_head().unwrap())
        .unwrap();
    let now = *session.durable_shown().unwrap().head();
    assert_eq!(now.position().head(), basis.position().head());
    assert_ne!(
        now.position().movement_generation(),
        basis.position().movement_generation()
    );
    let stale = session.act(
        worth_query_host::Run::reviewed(&basis, key(), who, ApplyBatch {}),
        |_, _| -> Result<(), Error> { panic!("a stale review passed") },
    );
    assert!(matches!(stale, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"));
    assert_eq!(session.branch_head().unwrap(), *now.position());
    assert_eq!(session.pin().unwrap().view(row).unwrap().y, 2);
    session
        .act(
            worth_query_host::Run::reviewed(&now, key(), who, ApplyBatch {}),
            |w, _| w.set(row, Part::Y, 4),
        )
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(session.pin().unwrap().view(row).unwrap().y, 4);
}

#[test]
fn a_move_after_review_refuses_even_a_disjoint_write_without_rebase_or_retry() {
    for round_trip in [false, true] {
        let (home, session) = editor_home();
        let who = session.principal();
        let peer = home.session(who).unwrap();
        let (row, _) = session
            .act(Run::fresh(who, Edit {}), |w, _| {
                w.insert(part("basis", 1, 2))
            })
            .and_then(Acted::executed)
            .unwrap();
        let basis = *session.durable_shown().unwrap().head();
        let mut calls = 0;
        let result = session.act(
            worth_query_host::Run::reviewed(&basis, key(), who, ApplyBatch {}),
            |w, _| {
                calls += 1;
                w.set(row, Part::Y, 8)?;
                if round_trip {
                    peer.history().undo(&peer.branch_head()?)?;
                    peer.history().redo(&peer.branch_head()?)?;
                } else {
                    peer.act(Run::fresh(who, Edit {}), |p, _| p.set(row, Part::X, 7))?
                        .executed()?;
                }
                Ok(())
            },
        );
        assert!(
            matches!(result, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"),
            "{result:?}"
        );
        assert_eq!(calls, 1);
        let current = *session.durable_shown().unwrap().head();
        assert_eq!(
            basis.position().head() == current.position().head(),
            round_trip
        );
        assert_eq!(session.pin().unwrap().view(row).unwrap().y, 2);
        session
            .act(
                worth_query_host::Run::reviewed(&current, key(), who, ApplyBatch {}),
                |w, _| w.set(row, Part::Y, 9),
            )
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(session.pin().unwrap().view(row).unwrap().y, 9);
    }
}

#[test]
fn a_matching_commit_in_another_home_or_branch_cannot_authorize_a_write() {
    let (home, session) = editor_home();
    let who = session.principal();
    let before = *session.durable_shown().unwrap().head();
    let other = home.session(who).unwrap();
    other
        .branches()
        .switch(session.branches().create("review").unwrap())
        .unwrap();
    let config = HomeConfig::new(
        HomeId::from_bytes([88; 16]),
        clock(),
        CursorKey::new([1; 32]),
    )
    .action_issuer::<Invoice, _>(issuer());
    let foreign = open_on(RamMedia::new(&RamDisk::new()), config);
    let stranger = foreign
        .session(principal(&foreign, "editor", EDITOR))
        .unwrap();
    for token in [
        *other.durable_shown().unwrap().head(),
        *stranger.durable_shown().unwrap().head(),
    ] {
        assert_eq!(before.position().head(), token.position().head());
        let refused = session.act(
            worth_query_host::Run::reviewed(&token, key(), who, ApplyBatch {}),
            |_, _| -> Result<(), Error> { panic!("foreign review") },
        );
        assert!(matches!(refused, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"));
        assert_eq!(session.branch_head().unwrap(), *before.position());
    }
    session
        .act(
            worth_query_host::Run::reviewed(&before, key(), who, ApplyBatch {}),
            |_, _| Ok(()),
        )
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn two_contenders_leave_the_first_claim_intact_and_only_one_effect_lands() {
    let (home, writer, who) = ops(&clock());
    let row = ticket(&writer);
    let basis = *writer.durable_shown().unwrap().head();
    let ((), committed) = writer
        .act(
            worth_query_host::Run::reviewed(&basis, key(), row.id(), ReviewNotify { ticket: row }),
            |w, _| {
                w.set(row, Ticket::SENT, 1)?;
                w.send(&intent(7))?;
                for _ in 0..2 {
                    let peer = home.session(who)?;
                    let other = std::thread::scope(|scope| {
                        scope
                            .spawn(|| {
                                peer.act(
                                    worth_query_host::Run::reviewed(
                                        &basis,
                                        key(),
                                        row.id(),
                                        ReviewNotify { ticket: row },
                                    ),
                                    |_, _| -> Result<(), Error> { panic!("a contender ran") },
                                )
                            })
                            .join()
                            .unwrap()
                    })?;
                    assert!(matches!(other, Acted::InFlight));
                }
                Ok(())
            },
        )
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(writer.pin().unwrap().row(row).unwrap().sent, 1);
    assert_eq!(committed.effects().len(), 1);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .due_effects(8)
            .unwrap()
            .len(),
        1
    );
    let retry = writer.act(
        worth_query_host::Run::reviewed(&basis, key(), row.id(), ReviewNotify { ticket: row }),
        |_, _| Ok(()),
    );
    assert!(matches!(retry, Ok(Acted::Replayed { stamp, effects, .. })
        if stamp == committed.stamp() && effects.len() == 1 && effects[0].id() == committed.effects()[0]));
}

#[test]
fn changing_payload_action_or_subject_cannot_replay_another_authorization() {
    let (_home, writer, _) = ops(&clock());
    let first = ticket(&writer);
    let second = ticket(&writer);
    let basis = *writer.durable_shown().unwrap().head();
    let omitted = writer.act(
        worth_query_host::Run::reviewed(
            &basis,
            RunKey::unbounded([17; 32]),
            first.id(),
            ReviewNotify { ticket: first },
        ),
        |_, _| -> Result<(), Error> { panic!("unbound payload ran") },
    );
    assert!(matches!(omitted, Err(ref e) if e.code() == "HOST_UNSUPPORTED"));
    writer
        .act(
            worth_query_host::Run::reviewed(
                &basis,
                key(),
                first.id(),
                ReviewNotify { ticket: first },
            ),
            |w, _| w.send(&intent(7)),
        )
        .and_then(Acted::executed)
        .unwrap();
    let changed_action = writer.act(
        worth_query_host::Run::reviewed(&basis, key(), first.id(), ReviewEdit {}),
        |_, _| -> Result<(), Error> { panic!("changed action ran") },
    );
    assert!(matches!(changed_action, Ok(Acted::Conflict)));
    let changed_payload = writer.act(
        worth_query_host::Run::reviewed(
            &basis,
            key().with_request([8; 32]),
            first.id(),
            ReviewNotify { ticket: first },
        ),
        |_, _| -> Result<(), Error> { panic!("changed payload ran") },
    );
    let changed_subject = writer.act(
        worth_query_host::Run::reviewed(
            &basis,
            key(),
            second.id(),
            ReviewNotify { ticket: second },
        ),
        |_, _| -> Result<(), Error> { panic!("changed subject ran") },
    );
    assert!(
        matches!(changed_payload, Ok(Acted::Conflict)),
        "{changed_payload:?}"
    );
    assert!(
        matches!(changed_subject, Ok(Acted::Conflict)),
        "{changed_subject:?}"
    );
}

#[test]
fn losing_branch_access_hides_the_receipt_even_without_a_declared_subject_ability() {
    let (home, session) = editor_home();
    let who = session.principal();
    let basis = *session.durable_shown().unwrap().head();
    let apply = || {
        session.act(
            worth_query_host::Run::reviewed(&basis, key(), who, ApplyBatch {}),
            |w, _| w.insert(part("restricted", 1, 2)),
        )
    };
    apply().and_then(Acted::executed).unwrap();
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Branch(MAIN),
            worth_query_host::grant_named(b"editor@main"),
        )
    })
    .unwrap();
    assert!(
        matches!(apply(), Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized)
    );
}

#[test]
fn a_downgraded_editor_cannot_replay_with_only_read_access_to_the_branch() {
    let (home, session) = editor_home();
    let who = session.principal();
    let apply = || {
        session.act(
            {
                let request = Run::fresh(who, Edit {});
                match keyed() {
                    Some(key) => request.with_request_key(key),
                    None => request,
                }
            },
            |w, _| w.insert(part("private", 1, 2)),
        )
    };
    let (row, _) = apply().and_then(Acted::executed).unwrap();
    let target = GrantTarget::Branch(MAIN);
    grant(&home, ("reader", who), VIEWER, target);
    home.govern(|tx| tx.revoke(target, worth_query_host::grant_named(b"editor@main")))
        .unwrap();
    assert!(session.pin().unwrap().exists(row).unwrap());
    let retry = apply();
    assert!(
        matches!(retry, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{retry:?}"
    );
}

mod retries;
