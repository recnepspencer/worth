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
            .unwrap(),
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
    use worth_query_host::{Acted, Run, RunKey};
    use worth_query_open::{RamDisk, RamMedia};
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
    let who = principal(&home, "editor", EDITOR);
    let session = home.session(who).unwrap();
    let part = bolt(&session);
    set_y(&session, part, 1);
    let run = Some(RunKey::unbounded([4; 32]).with_request([5; 32]));
    hooks.apply_batch_calls.store(0, Ordering::SeqCst);
    let write = || {
        let request = Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::PauseFirstAttempt, CadOp::SetPartY { part, y: 3 }],
            },
        });
        session.act(match run {
            Some(key) => request.with_request_key(key),
            None => request,
        })
    };
    let first = std::thread::scope(|scope| {
        let acting = scope.spawn(write);
        hooks.apply_batch_pause.wait_entered();
        let peer = home.session(who).unwrap();
        peer.history().undo(&peer.branch_head().unwrap()).unwrap();
        hooks.apply_batch_pause.release();
        acting.join().unwrap()
    });
    assert!(matches!(first.unwrap(), Acted::Executed(..)));
    assert!(matches!(write().unwrap(), Acted::Replayed { .. }));
    assert_eq!(hooks.apply_batch_calls.load(Ordering::SeqCst), 2);
    assert_eq!(head_y(&session, part), 3);
}

/// Advance a keeper beyond the current line's own redo tip, making it a
/// distinct selectable future.
fn ahead() -> (
    worth_query_host::Home<super::Cad>,
    super::Session<super::Cad>,
    super::Session<super::Cad>,
    worth_query_host::BranchId,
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
    (home, session, peer, keeper)
}

#[test]
fn selecting_an_advanced_keeper_publishes_nothing() {
    let (home, session, peer, keeper) = ahead();
    let head = peer.branch_head().unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    assert_eq!(
        session
            .history()
            .redo_line(&session.branch_head().unwrap(), keeper)
            .unwrap(),
        super::HistoryStep::Selected { line: keeper, head }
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
    let (_home, session, peer, keeper) = ahead();
    let from = session.branch_head().unwrap();
    let target = peer.branch_head().unwrap();
    peer.history().undo(&target).unwrap();
    assert!(session.history().redo_line(&from, keeper).is_err());
    assert_eq!(session.branch_head().unwrap(), from);
    peer.history().redo(&peer.branch_head().unwrap()).unwrap();
    assert_eq!(peer.branch_head().unwrap().head(), target.head());
    assert!(session.history().redo_line(&from, keeper).is_ok());
}
