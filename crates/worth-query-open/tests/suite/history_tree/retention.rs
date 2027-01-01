use super::*;
use worth_query_ops::OpsSessionExt;

#[test]
fn a_visible_bookmark_cannot_cost_an_editor_their_last_future() {
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let part = bolt(&editor);
    editor
        .history()
        .bookmark(worth_query_host::BookmarkOp::Create("start"))
        .unwrap();
    set_y(&editor, part, 1);
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    let future = editor.history().lines().unwrap()[0].line();
    set_y(&editor, part, 2);
    assert_eq!(viewer.history().bookmarks().unwrap().len(), 1);
    assert!(matches!(
        viewer.history().bookmark(worth_query_host::BookmarkOp::Goto("start")),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
    assert_eq!(viewer.current_branch().unwrap(), MAIN);
    assert_eq!(editor.history().lines().unwrap()[0].line(), future);
    editor.history().checkout(future).unwrap();
    assert_eq!(head_y(&editor, part), 1);
}

#[test]
fn refused_redo_keeps_the_original_standing() {
    use super::super::fixture::grant;
    use worth_query_host::GrantTarget;
    let (home, editor) = editor_home();
    let who = principal(&home, "limited", VIEWER);
    grant(
        &home,
        ("may commit", who),
        EDITOR,
        GrantTarget::Branch(MAIN),
    );
    let limited = home.session(who).unwrap();
    let part = bolt(&editor);
    let original = editor.branches().create("other").unwrap();
    limited.branches().switch(original).unwrap();
    set_y(&editor, part, 1);
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        limited.pin().unwrap().commit(),
        editor.pin().unwrap().commit()
    );
    let offer = limited
        .history()
        .futures(&limited.branch_head().unwrap())
        .unwrap()
        .into_iter()
        .find(|o| o.line() == MAIN)
        .unwrap();
    assert!(matches!(
        limited.history().redo_to(&offer),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
    assert_eq!(limited.current_branch().unwrap(), original);
    assert_eq!(head_y(&editor, part), 0);
}

#[test]
fn retention_skips_a_line_under_a_gesture_and_prunes_the_next_one() {
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 2,
            ..Default::default()
        }),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let part = bolt(&editor);
    let history = &editor;
    set_y(&editor, part, 1);
    history
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    let first = history.history().lines().unwrap()[0].line();
    history.history().checkout(first).unwrap();
    let gesture = editor.begin_gesture().unwrap();
    history.history().checkout(MAIN).unwrap();
    set_y(&editor, part, 2);
    history
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    let second = history.history().lines().unwrap()[1].line();
    set_y(&editor, part, 3);
    let step = history
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        step,
        HistoryStep::Moved {
            line: MAIN,
            selected: true,
            head: editor.branch_head().unwrap()
        }
    );
    assert_eq!(head_y(&editor, part), 0);
    assert_eq!(
        history.history().checkout(second).unwrap(),
        HistoryStep::TruncatedBoundary
    );
    history.history().checkout(first).unwrap();
    assert_eq!(head_y(&editor, part), 1);
    drop(gesture);
}

#[test]
fn redo_choices_hide_a_peer_move_from_unreadable_sessions_and_reject_stale_heads() {
    let (home, session) = editor_home();
    bolt(&session);
    let seen = session.branch_head().unwrap();
    let peer = home.session(session.principal()).unwrap();
    peer.history().undo(&seen).unwrap();
    let moved = peer.branch_head().unwrap();
    let stranger = home
        .session(
            home.govern(|tx| tx.set_principal(b"stranger", true))
                .unwrap()
                .0,
        )
        .unwrap();
    assert!(stranger.history().futures(&seen).unwrap().is_empty());
    assert!(matches!(
        session.history().futures(&seen),
        Err(ref __e) if __e.code() == "REL_HEAD_MOVED"
    ));
    assert_eq!(session.branch_head().unwrap(), moved);
    assert!(!session.history().futures(&moved).unwrap().is_empty());
}

#[test]
fn returning_to_the_same_commit_invalidates_the_old_generation() {
    let (_home, session) = editor_home();
    bolt(&session);
    let seen = session.branch_head().unwrap();
    let history = &session;
    let HistoryStep::Moved { head: rewound, .. } = history.history().undo(&seen).unwrap() else {
        panic!("expected undo")
    };
    let HistoryStep::Moved { head: returned, .. } = history.history().redo(&rewound).unwrap()
    else {
        panic!("expected redo")
    };
    assert_eq!(returned.head(), seen.head());
    assert_eq!(
        returned.movement_generation(),
        seen.movement_generation() + 2
    );
    for result in [
        history.history().undo(&seen),
        history.history().redo(&rewound),
    ] {
        assert!(matches!(result, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"));
    }
    assert_eq!(session.branch_head().unwrap(), returned);
}

#[test]
fn a_landed_redo_survives_a_competing_switch_and_a_later_writer() {
    use super::super::lean_vectors::{definition, numbers};
    use std::sync::Arc;
    let (home, session) = editor_home();
    let session = Arc::new(session);
    let part = bolt(&session);
    let base = session.branch_head().unwrap();
    let elsewhere = session.branches().create("elsewhere").unwrap();
    for y in [1, 2] {
        let (_, receipt) = session
            .observe_publication(|session| {
                session.act(super::super::fixture::EditCad {
                    batch: super::super::fixture::CadOps {
                        ops: vec![
                            super::super::fixture::CadOp::UndoGroup { group: 7 },
                            super::super::fixture::CadOp::SetPartY { part, y },
                        ],
                    },
                })
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap();
        assert_eq!(receipt.head(), Some(session.branch_head().unwrap()));
    }
    let seen = session.branch_head().unwrap();
    let history = &session;
    let HistoryStep::Moved { head: undo, .. } = history.history().undo(&seen).unwrap() else {
        panic!("undo")
    };
    let offer = history.history().futures(&undo).unwrap()[0];
    let following = session.clone();
    let writer = home.session(session.principal()).unwrap();
    let changes = session.changes().unwrap();
    let once = std::sync::atomic::AtomicBool::new(true);
    changes
        .on_dirty(move || {
            if once.swap(false, std::sync::atomic::Ordering::SeqCst) {
                following.branches().switch(elsewhere).unwrap();
                set_y(&writer, part, 3);
            }
        })
        .unwrap();
    let HistoryStep::Moved {
        line: MAIN,
        head: cut,
        selected,
    } = history.history().redo_to(&offer).unwrap()
    else {
        panic!("redo")
    };
    assert_eq!(session.current_branch().unwrap(), elsewhere);
    assert_eq!(head_y(&session, part), 0);
    let peer = home.session(session.principal()).unwrap();
    let offered = peer.branch_head().unwrap();
    let origin = session.branch_head().unwrap();
    let ahead = session
        .history()
        .futures(&origin)
        .unwrap()
        .into_iter()
        .find(|o| o.line() == MAIN)
        .unwrap();
    let selection = session.history().redo_to(&ahead).unwrap();
    assert_eq!(head_y(&session, part), 3);
    let stale = history.history().undo(&seen);
    session.history().checkout(elsewhere).unwrap();
    let refused = || {
        let error = session.history().redo_to(&ahead).unwrap_err();
        assert_eq!(session.branch_head().unwrap(), origin);
        error.code() == "REL_HEAD_MOVED" && error.head_moved_branch() == Some(MAIN)
    };
    peer.history().undo(&offered).unwrap();
    let away = refused();
    let local = peer
        .history()
        .futures(&peer.branch_head().unwrap())
        .unwrap()
        .into_iter()
        .find(|o| o.line() == MAIN)
        .unwrap();
    let HistoryStep::Moved { head: returned, .. } = peer.history().redo_to(&local).unwrap() else {
        panic!("expected an in-place redo")
    };
    assert_eq!(peer.branch_head().unwrap(), returned);
    let observations = vec![
        if undo.head() == base.head() { 0 } else { 1 },
        undo.movement_generation() - base.movement_generation(),
        if cut.head() == seen.head() { 2 } else { 3 },
        cut.movement_generation() - base.movement_generation(),
        u64::from(matches!(stale, Err(ref e) if e.code() == "REL_HEAD_MOVED")),
        u64::from(!selected),
        u64::from(matches!(
            selection,
            HistoryStep::Selected { line: MAIN, head } if head == offered
        )),
        u64::from(away),
        u64::from(
            returned.head() == offered.head()
                && returned.movement_generation() == offered.movement_generation() + 2,
        ),
        u64::from(refused()),
    ];
    let model = include_str!("../../../../../proofs/lean/HostSoundness/HistoryInterleaving.lean");
    assert_eq!(observations, numbers(definition(model, "moveVector")));
}
