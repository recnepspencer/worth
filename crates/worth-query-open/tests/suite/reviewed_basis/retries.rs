use super::*;
use worth_query_ops::OpsSessionExt;

#[test]
fn a_viewer_cannot_distinguish_unused_in_flight_and_committed_keys() {
    let (home, writer) = editor_home();
    let who = principal(&home, "viewer", VIEWER);
    let viewer = home.session(who).unwrap();
    let subject = writer.principal();
    let probe = || {
        viewer.act(
            {
                let request = Run::fresh(subject, Edit {});
                match keyed() {
                    Some(key) => request.with_request_key(key),
                    None => request,
                }
            },
            |_, _| Ok(()),
        )
    };
    let unused = probe();
    let (in_flight, _) = writer
        .act(
            {
                let request = Run::fresh(subject, Edit {});
                match keyed() {
                    Some(key) => request.with_request_key(key),
                    None => request,
                }
            },
            |_, _| Ok(probe()),
        )
        .and_then(Acted::executed)
        .unwrap();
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
    let (_home, session) = editor_home();
    let shown = session.durable_shown().unwrap();
    let mut runs = 0;
    let mut attempt = |raw, payload| {
        let request = RunKey::unbounded([raw; 32]).with_request([payload; 32]);
        session.act(
            worth_query_host::Run::reviewed(
                shown.head(),
                request,
                session.principal(),
                ApplyBatch {},
            ),
            |w, _| {
                runs += 1;
                w.insert(part("original", i64::from(payload), 2))
            },
        )
    };
    let (row, receipt) = attempt(1, 7).and_then(Acted::executed).unwrap();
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
    assert_eq!(runs, 1);
    assert_eq!(session.branch_head().unwrap(), after);
    assert_eq!(session.pin().unwrap().view(row).unwrap().x, 7);
    let newer = session.durable_shown().unwrap();
    let reused = session.act(
        worth_query_host::Run::reviewed(
            newer.head(),
            RunKey::unbounded([1; 32]).with_request([7; 32]),
            session.principal(),
            ApplyBatch {},
        ),
        |_, _| -> Result<(), Error> { panic!("changed review ran") },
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
    let foreign = second.act(
        worth_query_host::Run::reviewed(review.head(), key(), subject, ApplyBatch {}),
        |_, _| -> Result<(), Error> { panic!("foreign review ran") },
    );
    assert!(foreign.is_err());
    let mut stamps = Vec::new();
    for session in [&editor, &second, &side] {
        let shown = session.durable_shown().unwrap();
        let (_, receipt) = session
            .act(
                worth_query_host::Run::reviewed(shown.head(), key(), subject, ApplyBatch {}),
                |_, _| Ok(()),
            )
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
        .act(Run::fresh(subject, Edit {}), |w, _| {
            w.insert(part("moved", 3, 4))
        })
        .and_then(Acted::executed)
        .unwrap();
    let probe = || {
        peer.act(
            worth_query_host::Run::reviewed(stale.head(), key(), subject, ApplyBatch {}),
            |_, _| -> Result<(), Error> { panic!("moved head entered draft") },
        )
    };
    let unused = probe();
    let shown = editor.durable_shown().unwrap();
    let (busy, _) = editor
        .act(
            worth_query_host::Run::reviewed(shown.head(), key(), subject, ApplyBatch {}),
            |_, _| Ok(probe()),
        )
        .and_then(Acted::executed)
        .unwrap();
    for answer in [unused, busy, probe()] {
        assert!(
            matches!(answer, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"),
            "{answer:?}"
        );
    }
    assert_eq!(editor.branch_head().unwrap(), *shown.head().position());
}
