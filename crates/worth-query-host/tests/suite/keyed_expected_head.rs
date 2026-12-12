//! A reviewed action can publish once at its exact basis. After that,
//! only current authority and the keyed request decide a replay.

use worth_query_host::{
    Ability, Acted, CursorKey, Error, ExpectedHeadToken, GrantTarget, Home, HomeConfig, HomeId,
    RamDisk, RamMedia, Run, RunKey, Session, Stamp, MAIN,
};

use super::effects_and_schedules::{intent, ops, ticket, Edit as EditTicket, Notify, Ticket};
use super::fixture::{
    clock, config, editor_home, grant, issuer, open_on, part, principal, Cad, Edit, Invoice, Part,
    EDITOR, VIEWER,
};

fn keyed() -> Run {
    Run::Keyed {
        key: RunKey::unbounded([17; 32]),
        request: [29; 32],
    }
}

fn replay(session: &Session<Cad>, basis: &ExpectedHeadToken, original: Stamp) {
    let retried = session.try_act::<Edit, (), Error>(keyed(), session.principal(), None, |w| {
        w.expect_head(basis)?;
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
        let (who, basis, original, row, divergent) = {
            let (home, opened) = Home::<Cad>::open(RamMedia::new(&disk), config()).unwrap();
            let who = principal(&home, "editor", EDITOR);
            let session = home.session(who).unwrap();
            let basis = session.expected_head().unwrap();
            let (row, committed) = session
                .try_act::<Edit, _, Error>(keyed(), who, None, |w| {
                    w.expect_head(&basis)?;
                    w.insert(part("reviewed", 1, 2))
                })
                .and_then(Acted::executed)
                .unwrap();
            let original = committed.stamp();
            assert_ne!(original, Stamp::ZERO);
            assert_eq!(original.epoch().get(), opened.epoch);
            assert_eq!(original.seq().get(), committed.lsn());
            replay(&session, &basis, original);
            session.history().undo().unwrap();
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
            (who, basis, committed, row, divergent)
        };
        disk.crash();
        let (home, opened) = Home::<Cad>::open(RamMedia::new(&disk), config()).unwrap();
        assert_eq!(opened.from_checkpoint, checkpoint);
        assert_eq!(opened.writer_active, !checkpoint);
        assert_eq!(
            opened.epoch,
            original.stamp().epoch().get() + u32::from(!checkpoint)
        );
        let session = home.session(who).unwrap();
        replay(&session, &basis, original.stamp());
        let view = session.pin().unwrap();
        assert!(!view.exists(row).unwrap());
        assert!(view.exists(divergent).unwrap());
        let (_, receipt) = session
            .act::<Edit, _>(Run::Fresh, who, None, |w| w.insert(part("after", 5, 6)))
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(
            receipt.stamp().epoch().get(),
            original.stamp().epoch().get() + 1
        );
        replay(&session, &basis, original.stamp());
    }
}

#[test]
fn an_empty_fresh_action_has_no_publication_stamp_but_a_keyed_receipt_does() {
    let (_home, session) = editor_home();
    let basis = session.expected_head().unwrap();
    let run = |mode| {
        session
            .act::<Edit, _>(mode, session.principal(), None, |w| w.expect_head(&basis))
            .and_then(Acted::executed)
            .unwrap()
            .1
    };
    assert_eq!(run(Run::Fresh).stamp(), Stamp::ZERO);
    let receipt = run(keyed());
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
    let basis = session.expected_head().unwrap();
    session.history().undo().unwrap();
    session.history().redo().unwrap();
    let now = session.expected_head().unwrap();
    assert_eq!(now.head(), basis.head());
    assert_ne!(now.movement_generation(), basis.movement_generation());
    let stale = session.act::<Edit, ()>(keyed(), who, None, |w| {
        w.expect_head(&basis)?;
        panic!("a stale review passed")
    });
    assert!(matches!(stale, Err(Error::HeadMoved { branch: MAIN })));
    let conflict = session.act::<Edit, _>(keyed(), who, None, |w| {
        w.expect_head(&now)?;
        w.set(row, Part::Y, 3)?;
        w.expect_head(&basis)
    });
    assert!(matches!(conflict, Err(Error::HeadMoved { branch: MAIN })));
    assert_eq!(session.expected_head().unwrap(), now);
    assert_eq!(session.pin().unwrap().view(row).unwrap().y, 2);
    session
        .act::<Edit, _>(keyed(), who, None, |w| {
            w.expect_head(&now)?;
            w.expect_head(&now)?;
            w.set(row, Part::Y, 4)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(session.pin().unwrap().view(row).unwrap().y, 4);
}

#[test]
fn a_move_after_review_refuses_even_a_disjoint_write_without_rebase_or_retry() {
    for run in [Run::Fresh, keyed()] {
        for round_trip in [false, true] {
            let (home, session) = editor_home();
            let who = session.principal();
            let peer = home.session(who).unwrap();
            let (row, _) = session
                .act::<Edit, _>(Run::Fresh, who, None, |w| w.insert(part("basis", 1, 2)))
                .and_then(Acted::executed)
                .unwrap();
            let basis = session.expected_head().unwrap();
            let mut calls = 0;
            let result = session.act::<Edit, _>(run, who, None, |w| {
                calls += 1;
                w.expect_head(&basis)?;
                w.set(row, Part::Y, 8)?;
                if round_trip {
                    peer.history().undo()?;
                    peer.history().redo()?;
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
            let current = session.expected_head().unwrap();
            assert_eq!(basis.head() == current.head(), round_trip);
            assert_eq!(session.pin().unwrap().view(row).unwrap().y, 2);
            session
                .act::<Edit, _>(run, who, None, |w| {
                    w.expect_head(&current)?;
                    w.set(row, Part::Y, 9)
                })
                .and_then(Acted::executed)
                .unwrap();
            assert_eq!(session.pin().unwrap().view(row).unwrap().y, 9);
        }
    }
}

#[test]
fn a_matching_commit_in_another_home_or_branch_cannot_authorize_a_write() {
    let (home, session) = editor_home();
    let who = session.principal();
    let before = session.expected_head().unwrap();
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
        other.expected_head().unwrap(),
        stranger.expected_head().unwrap(),
    ] {
        assert_eq!(before.head(), token.head());
        for run in [Run::Fresh, keyed()] {
            let refused = session.act::<Edit, _>(run, who, None, |w| {
                w.insert(part("foreign", 1, 2))?;
                w.expect_head(&token)
            });
            assert!(matches!(refused, Err(Error::HeadMoved { branch: MAIN })));
            assert_eq!(session.expected_head().unwrap(), before);
        }
    }
    session
        .act::<Edit, _>(keyed(), who, None, |w| w.expect_head(&before))
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn two_contenders_leave_the_first_claim_intact_and_only_one_effect_lands() {
    let (home, writer, who) = ops(&clock());
    let row = ticket(&writer);
    let basis = writer.expected_head().unwrap();
    let ((), committed) = writer
        .act::<Notify, _>(keyed(), row.id(), None, |w| {
            w.expect_head(&basis)?;
            w.set(row, Ticket::SENT, 1)?;
            w.send_effect(intent(7))?;
            for _ in 0..2 {
                let peer = home.session(who)?;
                let other = std::thread::scope(|scope| {
                    scope
                        .spawn(|| {
                            peer.act::<Notify, ()>(keyed(), row.id(), None, |p| {
                                p.expect_head(&basis)?;
                                panic!("a contender ran")
                            })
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
    let retry = writer.act::<Notify, _>(keyed(), row.id(), None, |w| w.expect_head(&basis));
    assert!(matches!(retry, Ok(Acted::Replayed { stamp, effects, .. })
        if stamp == committed.stamp() && effects.len() == 1 && effects[0].id() == committed.effects()[0]));
}

#[test]
fn changing_action_or_subject_cannot_replay_another_authorization() {
    let (_home, writer, _) = ops(&clock());
    let first = ticket(&writer);
    let second = ticket(&writer);
    let basis = writer.expected_head().unwrap();
    writer
        .act::<Notify, _>(keyed(), first.id(), None, |w| {
            w.expect_head(&basis)?;
            w.send_effect(intent(7))
        })
        .and_then(Acted::executed)
        .unwrap();
    let changed_action =
        writer.act::<EditTicket, ()>(keyed(), first.id(), None, |_| panic!("changed action ran"));
    let changed_subject = writer.act::<Notify, ()>(keyed(), second.id(), None, |_| {
        panic!("changed subject ran")
    });
    assert!(
        matches!(changed_action, Ok(Acted::Conflict)),
        "{changed_action:?}"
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
    let basis = session.expected_head().unwrap();
    let apply = || {
        session.act::<Edit, _>(keyed(), who, None, |w| {
            w.expect_head(&basis)?;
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
fn ignoring_a_stale_head_cannot_publish_or_consume_the_key() {
    let (_home, session) = editor_home();
    let who = session.principal();
    let stale = session.expected_head().unwrap();
    let (row, _) = session
        .act::<Edit, _>(Run::Fresh, who, None, |w| w.insert(part("current", 1, 2)))
        .and_then(Acted::executed)
        .unwrap();
    let current = session.expected_head().unwrap();
    for run in [Run::Fresh, keyed()] {
        let result = session.act::<Edit, _>(run, who, None, |w| {
            let _ = w.expect_head(&stale);
            w.set(row, Part::Y, 8)
        });
        assert!(
            matches!(result, Err(Error::HeadMoved { branch: MAIN })),
            "{result:?}"
        );
        assert_eq!(session.expected_head().unwrap(), current);
        assert_eq!(session.pin().unwrap().view(row).unwrap().y, 2);
    }
    session
        .act::<Edit, _>(keyed(), who, None, |w| w.expect_head(&current))
        .and_then(Acted::executed)
        .unwrap();
}
