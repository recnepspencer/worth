use super::*;
use worth_query_ops::OpsSessionExt;

#[test]
fn a_viewer_cannot_distinguish_unused_in_flight_and_committed_keys() {
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
    let writer = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let who = principal(&home, "viewer", VIEWER);
    let viewer = home.session(who).unwrap();
    let probe = || {
        let request = EditCad {
            batch: CadOps::default(),
        };
        match keyed() {
            Some(key) => viewer.act_keyed(key, request),
            None => viewer.act(request),
        }
    };
    let unused = probe();
    let in_flight = std::thread::scope(|scope| {
        let acting = scope.spawn(|| {
            let request = EditCad {
                batch: CadOps {
                    ops: vec![CadOp::Pause],
                },
            };
            match keyed() {
                Some(key) => writer.act_keyed(key, request),
                None => writer.act(request),
            }
        });
        hooks.apply_batch_pause.wait_entered();
        let seen = probe();
        hooks.apply_batch_pause.release();
        acting.join().unwrap().unwrap();
        seen
    });
    for result in [unused, in_flight, probe()] {
        let Err(ref error) = result else {
            panic!("key state disclosed: {result:?}");
        };
        let worth_query_runtime::ErrorInner::Authz(denied) =
            worth_query_runtime::error_inner(error)
        else {
            panic!("key state disclosed: {result:?}");
        };
        assert_eq!(
            **denied,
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
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let shown = session.durable_shown().unwrap();
    let attempt = |raw, payload| {
        let request = IdempotencyKey::unbounded([raw; 32]);
        session.execute(
            &session
                .plan_reviewed(
                    shown.head(),
                    request,
                    ApplyBatch {
                        insert_name: Some(text("original")),
                        insert_x: Some(i64::from(payload)),
                        ..ApplyBatch::empty()
                    },
                )
                .unwrap(),
            None,
        )
    };
    let row = attempt(1, 7).unwrap();
    let row = row.unwrap();
    let after = session.branch_head().unwrap();
    assert_ne!(shown.head().position(), &after);
    let classify = |answer: Result<_, worth_query_host::Error>| match answer
        .map_err(worth_query_host::Refused::from)
    {
        Ok(Some(id)) if id == row => 1,
        Err(worth_query_host::Refused::IdempotencyConflict {}) => 2,
        Err(ref __e) if __e.code() == "REL_HEAD_MOVED" => 3,
        other => panic!("unexpected response {other:?}"),
    };
    let trace = vec![
        0,
        classify(attempt(1, 7)),
        classify(attempt(1, 8)),
        classify(attempt(2, 7)),
    ];
    assert_eq!(trace, super::super::live_frames::vector("reviewedVector"));
    assert_eq!(
        hooks
            .apply_batch_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_eq!(session.branch_head().unwrap(), after);
    assert_eq!(session.pin().unwrap().view(row).unwrap().x, 7);
    let newer = session.durable_shown().unwrap();
    let reused = session.execute(
        &session
            .plan_reviewed(
                newer.head(),
                IdempotencyKey::unbounded([1; 32]),
                ApplyBatch {
                    panic_if_ran: true,
                    ..ApplyBatch::empty()
                },
            )
            .unwrap(),
        None,
    );
    assert!(matches!(
        reused.map_err(worth_query_host::Refused::from),
        Err(worth_query_host::Refused::IdempotencyConflict {})
    ));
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
    let foreign = second.execute(
        &second
            .plan_reviewed(
                review.head(),
                key(),
                ApplyBatch {
                    panic_if_ran: true,
                    ..ApplyBatch::empty()
                },
            )
            .unwrap(),
        None,
    );
    assert!(foreign.is_err());
    let mut stamps = Vec::new();
    for session in [&editor, &second, &side] {
        let shown = session.durable_shown().unwrap();
        let (_, receipt) = session
            .observe_publication(|session| {
                session.execute(
                    &session
                        .plan_reviewed(shown.head(), key(), ApplyBatch::empty())
                        .unwrap(),
                    None,
                )
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap();
        assert!(!stamps.contains(&receipt.stamp()));
        stamps.push(receipt.stamp());
        let replayed = session.execute(
            &session
                .plan_reviewed(shown.head(), key(), ApplyBatch::empty())
                .unwrap(),
            None,
        );
        assert!(matches!(replayed, Ok(None)), "{replayed:?}");
    }
    let replayed = editor.execute(
        &editor
            .plan_reviewed(review.head(), key(), ApplyBatch::empty())
            .unwrap(),
        None,
    );
    assert!(matches!(replayed, Ok(None)), "{replayed:?}");
}

#[test]
fn another_editors_in_flight_claim_does_not_hide_a_stale_review() {
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let peer = home.session(principal(&home, "peer", EDITOR)).unwrap();
    let stale = peer.durable_shown().unwrap();
    editor
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: text("moved"),
            x: 3,
            y: 4,
        })
        .unwrap();
    let probe = || {
        peer.execute(
            &peer
                .plan_reviewed(
                    stale.head(),
                    key(),
                    ApplyBatch {
                        panic_if_ran: true,
                        ..ApplyBatch::empty()
                    },
                )
                .unwrap(),
            None,
        )
    };
    let unused = probe();
    let shown = editor.durable_shown().unwrap();
    let busy = std::thread::scope(|scope| {
        let acting = scope.spawn(|| {
            editor.execute(
                &editor
                    .plan_reviewed(
                        shown.head(),
                        key(),
                        ApplyBatch {
                            pause: true,
                            ..ApplyBatch::empty()
                        },
                    )
                    .unwrap(),
                None,
            )
        });
        hooks.apply_batch_pause.wait_entered();
        let seen = probe();
        hooks.apply_batch_pause.release();
        acting.join().unwrap().unwrap();
        seen
    });
    for answer in [unused, busy, probe()] {
        assert!(
            matches!(answer, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"),
            "{answer:?}"
        );
    }
    assert_eq!(editor.branch_head().unwrap(), *shown.head().position());
}
