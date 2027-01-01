use super::{bolt, editor_home, head_y, set_y};
#[test]
fn redo_on_a_keeper_never_offers_its_rewound_parent() {
    let (_home, session) = editor_home();
    let part = bolt(&session);
    set_y(&session, part, 1);
    set_y(&session, part, 2);
    let history = &session;
    history
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    let keeper = history.history().lines().unwrap()[0].line();
    history
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    history.history().checkout(keeper).unwrap();
    history
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        history
            .history()
            .futures(&session.branch_head().unwrap())
            .unwrap()
            .iter()
            .map(|o| o.line())
            .collect::<Vec<_>>(),
        [keeper]
    );
    history
        .history()
        .redo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(head_y(&session, part), 2);
}

#[test]
fn a_keyed_write_restarts_after_undo_and_replays_only_the_landing() {
    use super::super::fixture::{
        config, open_on_with_hooks, principal, CadHooks, CadOp, CadOps, EditCad, EDITOR,
    };
    use std::sync::atomic::Ordering;
    use worth_query_host::IdempotencyKey;
    use worth_query_open::{RamDisk, RamMedia};
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
    let who = principal(&home, "editor", EDITOR);
    let session = home.session(who).unwrap();
    let part = bolt(&session);
    set_y(&session, part, 1);
    let run = Some(IdempotencyKey::unbounded([4; 32]));
    hooks.apply_batch_calls.store(0, Ordering::SeqCst);
    let write = || {
        let request = EditCad {
            batch: CadOps {
                ops: vec![CadOp::PauseFirstAttempt, CadOp::SetPartY { part, y: 3 }],
            },
        };
        match run {
            Some(key) => session.act_keyed(key, request),
            None => session.act(request),
        }
    };
    let first = std::thread::scope(|scope| {
        let acting = scope.spawn(write);
        hooks.apply_batch_pause.wait_entered();
        let peer = home.session(who).unwrap();
        peer.history().undo(&peer.branch_head().unwrap()).unwrap();
        hooks.apply_batch_pause.release();
        acting.join().unwrap()
    });
    first.unwrap();
    write().unwrap();
    assert_eq!(hooks.apply_batch_calls.load(Ordering::SeqCst), 2);
    assert_eq!(head_y(&session, part), 3);
}

/// Advance a keeper beyond the current line's own redo tip, making it a
/// distinct selectable future.
fn ahead() -> (
    worth_query_host::Home<super::Cad>,
    super::Session<super::Cad>,
    super::Session<super::Cad>,
    worth_query_host::RedoOffer,
) {
    let (home, session) = editor_home();
    let part = bolt(&session);
    set_y(&session, part, 1);
    let history = session.history();
    history.undo(&session.branch_head().unwrap()).unwrap();
    let keeper = history.lines().unwrap()[0].line();
    let peer = home.session(session.principal()).unwrap();
    peer.history().checkout(keeper).unwrap();
    set_y(&peer, part, 2);
    let offer = history
        .futures(&session.branch_head().unwrap())
        .unwrap()
        .into_iter()
        .find(|o| o.line() == keeper)
        .unwrap();
    assert_eq!(offer.kind(), worth_query_host::RedoKind::AlreadyAhead);
    (home, session, peer, offer)
}

#[test]
fn selecting_an_advanced_keeper_publishes_nothing() {
    let (home, session, peer, offer) = ahead();
    let head = peer.branch_head().unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    assert_eq!(
        session.history().redo_to(&offer).unwrap(),
        super::HistoryStep::Selected {
            line: offer.line(),
            head
        }
    );
    assert_eq!(session.branch_head().unwrap(), head);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&before)
            .syncs(),
        0
    );
}

#[test]
fn moved_target_refuses_the_offer_without_switching() {
    let (_home, session, peer, offer) = ahead();
    let from = session.branch_head().unwrap();
    let target = peer.branch_head().unwrap();
    peer.history().undo(&target).unwrap();
    let refused = || {
        let error = session.history().redo_to(&offer).unwrap_err();
        assert_eq!(error.code(), "REL_HEAD_MOVED");
        assert_eq!(error.head_moved_branch(), Some(offer.line()));
        assert_eq!(session.branch_head().unwrap(), from);
    };
    refused();
    peer.history().redo(&peer.branch_head().unwrap()).unwrap();
    assert_eq!(peer.branch_head().unwrap().head(), target.head());
    assert_ne!(peer.branch_head().unwrap(), target);
    refused();
}

#[test]
fn delayed_redo_refuses_an_edited_future() {
    delayed_redo(false);
}

#[test]
fn delayed_redo_never_replays_a_future_rewound_to_the_shared_head() {
    delayed_redo(true);
}

fn delayed_redo(rewind: bool) {
    let (home, session) = editor_home();
    let part = bolt(&session);
    set_y(&session, part, 20);
    set_y(&session, part, 40);
    let history = session.history();
    history.undo(&session.branch_head().unwrap()).unwrap();
    set_y(&session, part, 60);
    history.undo(&session.branch_head().unwrap()).unwrap();
    let from = session.branch_head().unwrap();
    let offer = history
        .futures(&from)
        .unwrap()
        .into_iter()
        .find(|o| o.line() != from.branch())
        .unwrap();
    let peer = home.session(session.principal()).unwrap();
    assert_eq!(offer.kind(), worth_query_host::RedoKind::AlreadyAhead);
    peer.history().checkout(offer.line()).unwrap();
    assert_eq!(head_y(&peer, part), 40);
    if rewind {
        peer.history().undo(&peer.branch_head().unwrap()).unwrap();
        assert_eq!(peer.branch_head().unwrap().head(), from.head());
    } else {
        set_y(&peer, part, 80);
    }
    let target = peer.branch_head().unwrap();
    let ops = worth_query_ops::OpsHome::new(&home);
    let before = ops.media_counters();
    let lines = history.lines().unwrap();
    let result = history.redo_to(&offer);
    let error = result.unwrap_err();
    assert_eq!(error.code(), "REL_HEAD_MOVED");
    assert_eq!(error.head_moved_branch(), Some(offer.line()));
    let io = ops.media_counters().since(&before);
    assert_eq!((io.writes, io.syncs()), (0, 0));
    assert_eq!(history.lines().unwrap(), lines);
    assert_eq!(peer.branch_head().unwrap(), target);
    assert_eq!(session.branch_head().unwrap(), from);
}
