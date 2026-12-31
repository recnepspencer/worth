//! A reviewed action can publish once at its exact basis. After that,
//! only current authority and the keyed request decide a replay.

mod recovery;

use crate::suite::fixture::cad;
use worth_query_decl::Ability;
use worth_query_host::{
    Acted, CursorKey, Error, GrantTarget, Home, HomeConfig, HomeId, RamDisk, RamMedia,
    ReviewedHead, Run, RunKey, Session, Stamp, MAIN,
};

use super::effects_and_schedules::{intent, ops, ticket, ReviewEdit, ReviewNotify, Ticket};
use super::fixture::{
    clock, config, editor_home, grant, issuer, open_on, part, principal, ApplyBatch, Cad, Edit,
    Invoice, Part, EDITOR, VIEWER,
};

fn key() -> RunKey {
    RunKey::unbounded([17; 32]).with_request([29; 32])
}

fn keyed() -> Run {
    Run::Keyed {
        key: RunKey::unbounded([17; 32]),
        request: [29; 32],
    }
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
    let retried =
        session.try_act_reviewed::<ApplyBatch, (), Error>(basis, key(), subject, None, |_| {
            panic!("a replay must not run the reviewed edit")
        });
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
            let (home, opened) = cad(Home::<Cad>::builder(RamMedia::new(&disk), config()))
                .open()
                .unwrap();
            let who = principal(&home, "editor", EDITOR);
            let session = home.session(who).unwrap();
            let shown = session.durable_shown().unwrap();
            let token = shown.review_token().unwrap();
            let basis = *shown.head();
            let (row, committed) = session
                .try_act_reviewed::<ApplyBatch, _, Error>(&basis, key(), who, None, |w| {
                    w.insert(part("reviewed", 1, 2))
                })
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
                .act::<Edit, _>(Run::Fresh, who, None, |w| w.insert(part("different", 3, 4)))
                .and_then(Acted::executed)
                .unwrap();
            assert!(later.stamp() > original);
            replay(&session, &basis, original);
            if checkpoint {
                home.checkpoint().unwrap();
            }
            (who, token, original, row, divergent)
        };
        disk.crash();
        let (home, opened) = cad(Home::<Cad>::builder(RamMedia::new(&disk), config()))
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
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |_| Ok(()))
        .and_then(Acted::executed)
        .unwrap()
        .1;
    assert_eq!(fresh.stamp(), Stamp::ZERO);
    let receipt = session
        .act_reviewed::<ApplyBatch, _>(&basis, key(), session.principal(), None, |_| Ok(()))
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
        .act::<Edit, _>(Run::Fresh, who, None, |w| w.insert(part("review", 1, 2)))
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
    let stale = session.act_reviewed::<ApplyBatch, ()>(&basis, key(), who, None, |_| {
        panic!("a stale review passed")
    });
    assert!(matches!(stale, Err(Error::HeadMoved { branch: MAIN })));
    assert_eq!(session.branch_head().unwrap(), *now.position());
    assert_eq!(session.pin().unwrap().view(row).unwrap().y, 2);
    session
        .act_reviewed::<ApplyBatch, _>(&now, key(), who, None, |w| w.set(row, Part::Y, 4))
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
            .act::<Edit, _>(Run::Fresh, who, None, |w| w.insert(part("basis", 1, 2)))
            .and_then(Acted::executed)
            .unwrap();
        let basis = *session.durable_shown().unwrap().head();
        let mut calls = 0;
        let result = session.act_reviewed::<ApplyBatch, _>(&basis, key(), who, None, |w| {
            calls += 1;
            w.set(row, Part::Y, 8)?;
            if round_trip {
                peer.history().undo(&peer.branch_head()?)?;
                peer.history().redo(&peer.branch_head()?)?;
            } else {
                peer.act::<Edit, _>(Run::Fresh, who, None, |p| p.set(row, Part::X, 7))?
                    .executed()?;
            }
            Ok(())
        });
        assert!(
            matches!(result, Err(Error::HeadMoved { branch: MAIN })),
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
            .act_reviewed::<ApplyBatch, _>(&current, key(), who, None, |w| w.set(row, Part::Y, 9))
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
        let refused = session
            .act_reviewed::<ApplyBatch, ()>(&token, key(), who, None, |_| panic!("foreign review"));
        assert!(matches!(refused, Err(Error::HeadMoved { branch: MAIN })));
        assert_eq!(session.branch_head().unwrap(), *before.position());
    }
    session
        .act_reviewed::<ApplyBatch, _>(&before, key(), who, None, |_| Ok(()))
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn two_contenders_leave_the_first_claim_intact_and_only_one_effect_lands() {
    let (home, writer, who) = ops(&clock());
    let row = ticket(&writer);
    let basis = *writer.durable_shown().unwrap().head();
    let ((), committed) = writer
        .act_reviewed::<ReviewNotify, _>(&basis, key(), row.id(), None, |w| {
            w.set(row, Ticket::SENT, 1)?;
            w.send_effect(intent(7))?;
            for _ in 0..2 {
                let peer = home.session(who)?;
                let other = std::thread::scope(|scope| {
                    scope
                        .spawn(|| {
                            peer.act_reviewed::<ReviewNotify, ()>(
                                &basis,
                                key(),
                                row.id(),
                                None,
                                |_| panic!("a contender ran"),
                            )
                        })
                        .join()
                        .unwrap()
                })?;
                assert!(matches!(other, Acted::InFlight));
            }
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(writer.pin().unwrap().row(row).unwrap().sent, 1);
    assert_eq!(committed.effects().len(), 1);
    assert_eq!(home.effects().due_effects(8).unwrap().len(), 1);
    let retry = writer.act_reviewed::<ReviewNotify, _>(&basis, key(), row.id(), None, |_| Ok(()));
    assert!(matches!(retry, Ok(Acted::Replayed { stamp, effects, .. })
        if stamp == committed.stamp() && effects.len() == 1 && effects[0].id() == committed.effects()[0]));
}

#[test]
fn changing_payload_action_or_subject_cannot_replay_another_authorization() {
    let (_home, writer, _) = ops(&clock());
    let first = ticket(&writer);
    let second = ticket(&writer);
    let basis = *writer.durable_shown().unwrap().head();
    let omitted = writer.act_reviewed::<ReviewNotify, ()>(
        &basis,
        RunKey::unbounded([17; 32]),
        first.id(),
        None,
        |_| panic!("unbound payload ran"),
    );
    assert!(matches!(omitted, Err(Error::Unsupported { .. })));
    writer
        .act_reviewed::<ReviewNotify, _>(&basis, key(), first.id(), None, |w| {
            w.send_effect(intent(7))
        })
        .and_then(Acted::executed)
        .unwrap();
    let changed_action =
        writer.act_reviewed::<ReviewEdit, ()>(&basis, key(), first.id(), None, |_| {
            panic!("changed action ran")
        });
    assert!(matches!(changed_action, Ok(Acted::Conflict)));
    let changed_payload = writer.act_reviewed::<ReviewNotify, ()>(
        &basis,
        key().with_request([8; 32]),
        first.id(),
        None,
        |_| panic!("changed payload ran"),
    );
    let changed_subject =
        writer.act_reviewed::<ReviewNotify, ()>(&basis, key(), second.id(), None, |_| {
            panic!("changed subject ran")
        });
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
        session.act_reviewed::<ApplyBatch, _>(&basis, key(), who, None, |w| {
            w.insert(part("restricted", 1, 2))
        })
    };
    apply().and_then(Acted::executed).unwrap();
    let governance = home.governance();
    governance
        .revoke(
            GrantTarget::Branch(MAIN),
            governance.grant_id(b"editor@main"),
        )
        .unwrap();
    assert!(matches!(apply(), Err(Error::Authz(_))));
}

#[test]
fn a_downgraded_editor_cannot_replay_with_only_read_access_to_the_branch() {
    let (home, session) = editor_home();
    let who = session.principal();
    let apply = || session.act::<Edit, _>(keyed(), who, None, |w| w.insert(part("private", 1, 2)));
    let (row, _) = apply().and_then(Acted::executed).unwrap();
    let target = GrantTarget::Branch(MAIN);
    grant(&home, ("reader", who), VIEWER, target);
    let governance = home.governance();
    governance
        .revoke(target, governance.grant_id(b"editor@main"))
        .unwrap();
    assert!(session.pin().unwrap().exists(row).unwrap());
    let retry = apply();
    assert!(matches!(retry, Err(Error::Authz(_))), "{retry:?}");
}

#[test]
fn a_viewer_cannot_distinguish_unused_in_flight_and_committed_keys() {
    let (home, writer) = editor_home();
    let who = principal(&home, "viewer", VIEWER);
    let viewer = home.session(who).unwrap();
    let subject = writer.principal();
    let probe = || viewer.act::<Edit, _>(keyed(), subject, None, |_| Ok(()));
    let unused = probe();
    let (in_flight, _) = writer
        .act::<Edit, _>(keyed(), subject, None, |_| Ok(probe()))
        .and_then(Acted::executed)
        .unwrap();
    for result in [unused, in_flight, probe()] {
        let Err(Error::Authz(denied)) = result else {
            panic!("key state disclosed: {result:?}");
        };
        assert_eq!(
            *denied,
            worth_authz::Error::MissingRight {
                principal: who,
                ability: Ability::Commit,
                target: GrantTarget::Branch(MAIN),
            }
        );
    }
}

#[test]
fn a_lost_reply_replays_before_the_head_check_and_a_new_key_cannot_rebase() {
    let (_home, session) = editor_home();
    let shown = session.durable_shown().unwrap();
    let mut runs = 0;
    let mut attempt = |raw, payload| {
        let request = RunKey::unbounded([raw; 32]).with_request([payload; 32]);
        session.act_reviewed::<ApplyBatch, _>(
            shown.head(),
            request,
            session.principal(),
            None,
            |w| {
                runs += 1;
                w.insert(part("original", i64::from(payload), 2))
            },
        )
    };
    let (row, receipt) = attempt(1, 7).and_then(Acted::executed).unwrap();
    let after = session.branch_head().unwrap();
    assert_ne!(shown.head().position(), &after);
    let classify = |answer| match answer {
        Ok(Acted::Replayed { stamp, .. }) if stamp == receipt.stamp() => 1,
        Ok(Acted::Conflict) => 2,
        Err(Error::HeadMoved { branch: MAIN }) => 3,
        other => panic!("unexpected response {other:?}"),
    };
    let trace = vec![
        0,
        classify(attempt(1, 7)),
        classify(attempt(1, 8)),
        classify(attempt(2, 7)),
    ];
    assert_eq!(trace, super::live_frames::vector("reviewedVector"));
    assert_eq!(runs, 1);
    assert_eq!(session.branch_head().unwrap(), after);
    assert_eq!(session.pin().unwrap().view(row).unwrap().x, 7);
    let newer = session.durable_shown().unwrap();
    let reused = session.act_reviewed::<ApplyBatch, ()>(
        newer.head(),
        RunKey::unbounded([1; 32]).with_request([7; 32]),
        session.principal(),
        None,
        |_| panic!("changed review ran"),
    );
    assert!(matches!(reused, Ok(Acted::Conflict)));
}

#[test]
fn the_same_key_is_independent_across_readers_and_branches() {
    let (home, editor) = editor_home();
    let second = home.session(principal(&home, "second", EDITOR)).unwrap();
    let side = home.session(editor.principal()).unwrap();
    side.branches()
        .switch(editor.branches().create("side").unwrap())
        .unwrap();
    let review = editor.durable_shown().unwrap();
    let subject = editor.principal();
    let foreign =
        second.act_reviewed::<ApplyBatch, ()>(review.head(), key(), subject, None, |_| {
            panic!("foreign review ran")
        });
    assert!(foreign.is_err());
    let mut stamps = Vec::new();
    for session in [&editor, &second, &side] {
        let shown = session.durable_shown().unwrap();
        let (_, receipt) = session
            .act_reviewed::<ApplyBatch, _>(shown.head(), key(), subject, None, |_| Ok(()))
            .and_then(Acted::executed)
            .unwrap();
        assert!(!stamps.contains(&receipt.stamp()));
        stamps.push(receipt.stamp());
        replay_as(session, shown.head(), subject, receipt.stamp());
    }
    replay_as(&editor, review.head(), subject, stamps[0]);
}

#[test]
fn another_editors_in_flight_claim_does_not_hide_a_stale_review() {
    let (home, editor) = editor_home();
    let peer = home.session(principal(&home, "peer", EDITOR)).unwrap();
    let stale = peer.durable_shown().unwrap();
    let subject = editor.principal();
    editor
        .act::<Edit, _>(Run::Fresh, subject, None, |w| w.insert(part("moved", 3, 4)))
        .and_then(Acted::executed)
        .unwrap();
    let probe = || {
        peer.act_reviewed::<ApplyBatch, ()>(stale.head(), key(), subject, None, |_| {
            panic!("moved head entered draft")
        })
    };
    let unused = probe();
    let shown = editor.durable_shown().unwrap();
    let (busy, _) = editor
        .act_reviewed::<ApplyBatch, _>(shown.head(), key(), subject, None, |_| Ok(probe()))
        .and_then(Acted::executed)
        .unwrap();
    for answer in [unused, busy, probe()] {
        assert!(
            matches!(answer, Err(Error::HeadMoved { branch: MAIN })),
            "{answer:?}"
        );
    }
    assert_eq!(editor.branch_head().unwrap(), *shown.head().position());
}
