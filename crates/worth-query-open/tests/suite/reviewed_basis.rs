//! A reviewed action can publish once at its exact basis. After that,
//! only current authority and the keyed request decide a replay.

use worth_query_ops::OpsSessionExt;
mod recovery;

use crate::suite::fixture::cad;
use worth_query_decl::Ability;
use worth_query_host::{GrantTarget, HomeId, IdempotencyKey, ReviewedHead, Session, Stamp, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

use super::effects_and_schedules::{
    ops, ops_with_hooks, ticket, OpsEditOp, OpsHooks, OpsNotifyOp, ReviewEdit, ReviewNotify,
};
use super::fixture::{
    clock, config, editor_home, grant, issuer, open_on, open_on_with_hooks, principal, text,
    ApplyBatch, Cad, CadHooks, CadOp, CadOps, EditCad, Invoice, EDITOR, VIEWER,
};

fn key() -> IdempotencyKey {
    IdempotencyKey::unbounded([17; 32])
}

fn keyed() -> Option<worth_query_host::IdempotencyKey> {
    Some(IdempotencyKey::unbounded([17; 32]))
}

fn replay(
    session: &Session<Cad>,
    basis: &ReviewedHead,
    original: worth_query_decl::EntityRef<super::fixture::Part>,
) {
    let retried = session.execute(
        &session
            .plan_reviewed(
                basis,
                key(),
                ApplyBatch {
                    insert_name: Some(text("reviewed")),
                    insert_x: Some(1),
                    ..ApplyBatch::empty()
                },
            )
            .unwrap(),
        None,
    );
    assert!(
        matches!(retried, Ok(Some(id)) if id == original),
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
                .observe_publication(|session| {
                    session.execute(
                        &session
                            .plan_reviewed(
                                &basis,
                                key(),
                                ApplyBatch {
                                    insert_name: Some(text("reviewed")),
                                    insert_x: Some(1),
                                    ..ApplyBatch::empty()
                                },
                            )
                            .unwrap(),
                        None,
                    )
                })
                .map(|(made, receipt)| (made, receipt.unwrap()))
                .unwrap();
            let row = row.unwrap();
            let original = committed.stamp();
            assert_ne!(original, Stamp::ZERO);
            assert_eq!(original.epoch().get(), opened.epoch);
            assert_eq!(original.seq().get(), committed.lsn());
            replay(&session, &basis, row);
            session
                .history()
                .undo(&session.branch_head().unwrap())
                .unwrap();
            assert!(!session.pin().unwrap().exists(row).unwrap());
            replay(&session, &basis, row);
            let (divergent, later) = session
                .observe_publication(|session| {
                    session.act(crate::suite::fixture::InsertPart {
                        scope: None,
                        name: crate::suite::fixture::text("different"),
                        x: 3,
                        y: 4,
                    })
                })
                .map(|(made, receipt)| (made, receipt.unwrap()))
                .unwrap();
            assert!(later.stamp() > original);
            replay(&session, &basis, row);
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
        replay(&session, &basis, row);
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
        .observe_publication(|session| {
            session.act(EditCad {
                batch: CadOps::default(),
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap()
        .1;
    assert_eq!(fresh.stamp(), Stamp::ZERO);
    let receipt = session
        .observe_publication(|session| {
            session.execute(
                &session
                    .plan_reviewed(&basis, key(), ApplyBatch::empty())
                    .unwrap(),
                None,
            )
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap()
        .1;
    assert!(receipt.commit().is_none());
    assert_ne!(receipt.stamp(), Stamp::ZERO);
    let replayed = session.execute(
        &session
            .plan_reviewed(&basis, key(), ApplyBatch::empty())
            .unwrap(),
        None,
    );
    assert!(matches!(replayed, Ok(None)), "{replayed:?}");
}

#[test]
fn returning_to_the_same_commit_cannot_revive_a_review_or_consume_its_key() {
    let (_home, session) = editor_home();
    let row = session
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("review"),
            x: 1,
            y: 2,
        })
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
    let stale = session.execute(
        &session
            .plan_reviewed(
                &basis,
                key(),
                ApplyBatch {
                    panic_if_ran: true,
                    ..ApplyBatch::empty()
                },
            )
            .unwrap(),
        None,
    );
    assert!(matches!(stale, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"));
    assert_eq!(
        stale.as_ref().unwrap_err().moved_heads(),
        Some(&(*basis.position(), *now.position()))
    );
    assert_eq!(session.branch_head().unwrap(), *now.position());
    assert_eq!(session.pin().unwrap().view(row).unwrap().y, 2);
    session
        .execute(
            &session
                .plan_reviewed(
                    &now,
                    key(),
                    ApplyBatch {
                        set_part: Some(row),
                        set_y: Some(4),
                        ..ApplyBatch::empty()
                    },
                )
                .unwrap(),
            None,
        )
        .unwrap();
    assert_eq!(session.pin().unwrap().view(row).unwrap().y, 4);
}

#[test]
fn a_move_after_review_refuses_even_a_disjoint_write_without_rebase_or_retry() {
    use std::sync::atomic::Ordering;
    for round_trip in [false, true] {
        let hooks = CadHooks::default();
        let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
        let who = principal(&home, "editor", EDITOR);
        let session = home.session(who).unwrap();
        let peer = home.session(who).unwrap();
        let row = session
            .act(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("basis"),
                x: 1,
                y: 2,
            })
            .unwrap();
        let basis = *session.durable_shown().unwrap().head();
        let result = std::thread::scope(|scope| {
            let acting = scope.spawn(|| {
                session.execute(
                    &session
                        .plan_reviewed(
                            &basis,
                            key(),
                            ApplyBatch {
                                set_part: Some(row),
                                set_y: Some(8),
                                pause: true,
                                ..ApplyBatch::empty()
                            },
                        )
                        .unwrap(),
                    None,
                )
            });
            hooks.apply_batch_pause.wait_entered();
            if round_trip {
                peer.history().undo(&peer.branch_head().unwrap()).unwrap();
                peer.history().redo(&peer.branch_head().unwrap()).unwrap();
            } else {
                peer.act(crate::suite::fixture::SetPartX { part: row, x: 7 })
                    .unwrap();
            }
            hooks.apply_batch_pause.release();
            acting.join().unwrap()
        });
        assert!(
            matches!(result, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"),
            "{result:?}"
        );
        assert_eq!(hooks.apply_batch_calls.load(Ordering::SeqCst), 1);
        let current = *session.durable_shown().unwrap().head();
        assert_eq!(
            basis.position().head() == current.position().head(),
            round_trip
        );
        assert_eq!(session.pin().unwrap().view(row).unwrap().y, 2);
        session
            .execute(
                &session
                    .plan_reviewed(
                        &current,
                        key(),
                        ApplyBatch {
                            set_part: Some(row),
                            set_y: Some(9),
                            ..ApplyBatch::empty()
                        },
                    )
                    .unwrap(),
                None,
            )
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
        let refused = session.execute(
            &session
                .plan_reviewed(
                    &token,
                    key(),
                    ApplyBatch {
                        panic_if_ran: true,
                        ..ApplyBatch::empty()
                    },
                )
                .unwrap(),
            None,
        );
        assert!(matches!(refused, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"));
        assert_eq!(session.branch_head().unwrap(), *before.position());
    }
    session
        .execute(
            &session
                .plan_reviewed(&before, key(), ApplyBatch::empty())
                .unwrap(),
            None,
        )
        .unwrap();
}

#[test]
fn two_contenders_leave_the_first_claim_intact_and_only_one_effect_lands() {
    let hooks = OpsHooks::default();
    let (home, writer, who) = ops_with_hooks(&clock(), hooks.clone());
    let row = ticket(&writer);
    let basis = *writer.durable_shown().unwrap().head();
    let (original, committed) = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            writer
                .observe_publication(|session| {
                    session.execute(
                        &writer
                            .plan_reviewed(
                                &basis,
                                key(),
                                ReviewNotify {
                                    ticket: row,
                                    ops: worth_query_decl::BoundedVec::new(vec![
                                        OpsNotifyOp::SetTicketSent {
                                            ticket: row,
                                            sent: 1,
                                        },
                                        OpsNotifyOp::SendOpsEffect { operation: 7 },
                                        OpsNotifyOp::Pause,
                                    ])
                                    .unwrap(),
                                },
                            )
                            .unwrap(),
                        None,
                    )
                })
                .map(|(made, receipt)| (made, receipt.unwrap()))
        });
        hooks.notify_pause.wait_entered();
        for _ in 0..2 {
            let peer = home.session(who).unwrap();
            let other = peer
                .execute(
                    &peer
                        .plan_reviewed(
                            &basis,
                            key(),
                            ReviewNotify {
                                ticket: row,
                                ops: worth_query_decl::BoundedVec::new(vec![OpsNotifyOp::Panic])
                                    .unwrap(),
                            },
                        )
                        .unwrap(),
                    None,
                )
                .unwrap_err();
            assert!(matches!(
                worth_query_host::Refused::from(other),
                worth_query_host::Refused::InFlight
            ));
        }
        hooks.notify_pause.release();
        first.join().unwrap()
    })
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
    let retry = writer.execute(
        &writer
            .plan_reviewed(
                &basis,
                key(),
                ReviewNotify {
                    ticket: row,
                    ops: worth_query_decl::BoundedVec::new(vec![
                        OpsNotifyOp::SetTicketSent {
                            ticket: row,
                            sent: 1,
                        },
                        OpsNotifyOp::SendOpsEffect { operation: 7 },
                        OpsNotifyOp::Pause,
                    ])
                    .unwrap(),
                },
            )
            .unwrap(),
        None,
    );
    assert_eq!(retry.unwrap(), original);
    let due = worth_query_ops::OpsHome::new(&home).due_effects(8).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id(), committed.effects()[0]);
}

#[test]
fn changing_payload_action_or_subject_cannot_replay_another_authorization() {
    let (_home, writer, _) = ops(&clock());
    let first = ticket(&writer);
    let second = ticket(&writer);
    let basis = *writer.durable_shown().unwrap().head();
    writer
        .execute(
            &writer
                .plan_reviewed(
                    &basis,
                    key(),
                    ReviewNotify {
                        ticket: first,
                        ops: worth_query_decl::BoundedVec::new(vec![OpsNotifyOp::SendOpsEffect {
                            operation: 7,
                        }])
                        .unwrap(),
                    },
                )
                .unwrap(),
            None,
        )
        .unwrap();
    let changed_action = writer.execute(
        &writer
            .plan_reviewed(
                &basis,
                key(),
                ReviewEdit {
                    ops: worth_query_decl::BoundedVec::new(vec![OpsEditOp::Panic]).unwrap(),
                },
            )
            .unwrap(),
        None,
    );
    assert!(matches!(
        changed_action.map_err(worth_query_host::Refused::from),
        Err(worth_query_host::Refused::IdempotencyConflict {})
    ));
    let changed_payload = writer.execute(
        &writer
            .plan_reviewed(
                &basis,
                key(),
                ReviewNotify {
                    ticket: first,
                    ops: worth_query_decl::BoundedVec::new(vec![OpsNotifyOp::Panic]).unwrap(),
                },
            )
            .unwrap(),
        None,
    );
    let changed_subject = writer.execute(
        &writer
            .plan_reviewed(
                &basis,
                key(),
                ReviewNotify {
                    ticket: second,
                    ops: worth_query_decl::BoundedVec::new(vec![OpsNotifyOp::Panic]).unwrap(),
                },
            )
            .unwrap(),
        None,
    );
    assert!(
        matches!(
            changed_payload
                .as_ref()
                .map_err(|e| worth_query_host::Refused::from(e.clone())),
            Err(worth_query_host::Refused::IdempotencyConflict {})
        ),
        "{changed_payload:?}"
    );
    assert!(
        matches!(
            changed_subject
                .as_ref()
                .map_err(|e| worth_query_host::Refused::from(e.clone())),
            Err(worth_query_host::Refused::IdempotencyConflict {})
        ),
        "{changed_subject:?}"
    );
}

#[test]
fn losing_branch_access_hides_the_receipt_even_without_a_declared_subject_ability() {
    let (home, session) = editor_home();
    let basis = *session.durable_shown().unwrap().head();
    let apply = || {
        session.execute(
            &session
                .plan_reviewed(
                    &basis,
                    key(),
                    ApplyBatch {
                        insert_name: Some(text("restricted")),
                        insert_x: Some(1),
                        ..ApplyBatch::empty()
                    },
                )
                .unwrap(),
            None,
        )
    };
    apply().unwrap();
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
        let request = EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertPart {
                    scope: None,
                    name: text("private"),
                    x: 1,
                    y: 2,
                    cost: None,
                    notes: None,
                }],
            },
        };
        match keyed() {
            Some(key) => session.act_keyed(key, request),
            None => session.act(request),
        }
    };
    let res = apply().unwrap();
    let row = res.parts[0];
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
