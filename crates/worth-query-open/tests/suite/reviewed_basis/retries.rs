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
        let request = Run::fresh(EditCad {
            batch: CadOps::default(),
        });
        viewer.act(match keyed() {
            Some(key) => request.with_request_key(key),
            None => request,
        })
    };
    let unused = probe();
    let in_flight = std::thread::scope(|scope| {
        let acting = scope.spawn(|| {
            let request = Run::fresh(EditCad {
                batch: CadOps {
                    ops: vec![CadOp::Pause],
                },
            });
            writer
                .act(match keyed() {
                    Some(key) => request.with_request_key(key),
                    None => request,
                })
                .and_then(Acted::executed)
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
        let request = RunKey::unbounded([raw; 32]).with_request([payload; 32]);
        session.act(worth_query_host::Run::reviewed(
            shown.head(),
            request,
            ApplyBatch {
                insert_name: Some(text("original")),
                insert_x: Some(i64::from(payload)),
                ..ApplyBatch::empty()
            },
        ))
    };
    let (row, receipt) = attempt(1, 7).and_then(Acted::executed).unwrap();
    let row = row.unwrap();
    let after = session.branch_head().unwrap();
    assert_ne!(shown.head().position(), &after);
    let classify = |answer: Result<worth_query_host::Acted<_>, Error>| match answer {
        Ok(Acted::Replayed { stamp, .. }) if stamp == receipt.stamp() => 1,
        Ok(Acted::Conflict) => 2,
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
    let reused = session.act(worth_query_host::Run::reviewed(
        newer.head(),
        RunKey::unbounded([1; 32]).with_request([7; 32]),
        ApplyBatch {
            panic_if_ran: true,
            ..ApplyBatch::empty()
        },
    ));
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
    let foreign = second.act(worth_query_host::Run::reviewed(
        review.head(),
        key(),
        ApplyBatch {
            panic_if_ran: true,
            ..ApplyBatch::empty()
        },
    ));
    assert!(foreign.is_err());
    let mut stamps = Vec::new();
    for session in [&editor, &second, &side] {
        let shown = session.durable_shown().unwrap();
        let (_, receipt) = session
            .act(worth_query_host::Run::reviewed(
                shown.head(),
                key(),
                ApplyBatch::empty(),
            ))
            .and_then(Acted::executed)
            .unwrap();
        assert!(!stamps.contains(&receipt.stamp()));
        stamps.push(receipt.stamp());
        let replayed = session.act(worth_query_host::Run::reviewed(
            shown.head(),
            key(),
            ApplyBatch::empty(),
        ));
        assert!(
            matches!(replayed, Ok(Acted::Replayed { stamp, .. }) if stamp == receipt.stamp()),
            "{replayed:?}"
        );
    }
    let replayed = editor.act(worth_query_host::Run::reviewed(
        review.head(),
        key(),
        ApplyBatch::empty(),
    ));
    assert!(
        matches!(replayed, Ok(Acted::Replayed { stamp, .. }) if stamp == stamps[0]),
        "{replayed:?}"
    );
}

#[test]
fn another_editors_in_flight_claim_does_not_hide_a_stale_review() {
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let peer = home.session(principal(&home, "peer", EDITOR)).unwrap();
    let stale = peer.durable_shown().unwrap();
    editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: text("moved"),
            x: 3,
            y: 4,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let probe = || {
        peer.act(worth_query_host::Run::reviewed(
            stale.head(),
            key(),
            ApplyBatch {
                panic_if_ran: true,
                ..ApplyBatch::empty()
            },
        ))
    };
    let unused = probe();
    let shown = editor.durable_shown().unwrap();
    let busy = std::thread::scope(|scope| {
        let acting = scope.spawn(|| {
            editor
                .act(worth_query_host::Run::reviewed(
                    shown.head(),
                    key(),
                    ApplyBatch {
                        pause: true,
                        ..ApplyBatch::empty()
                    },
                ))
                .and_then(Acted::executed)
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
