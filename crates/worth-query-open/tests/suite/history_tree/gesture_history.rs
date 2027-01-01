use super::*;

fn undo(session: &Session<Cad>) {
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
}

fn redo(session: &Session<Cad>) {
    assert!(matches!(
        session
            .history()
            .redo(&session.branch_head().unwrap())
            .unwrap(),
        HistoryStep::Moved { .. }
    ));
}

#[test]
fn closing_a_gesture_releases_every_future_and_only_adopts_the_selected_head() {
    for close in ["adopt", "cancel", "drop"] {
        let (_home, session) = editor_home();
        let bolt = bolt(&session);
        let before = session.branch_head().unwrap();
        let gesture = session.begin_gesture().unwrap();
        session
            .branches()
            .switch(gesture.current_branch().unwrap())
            .unwrap();
        set_y(&session, bolt, 1);
        set_y(&session, bolt, 2);
        undo(&session);
        let offers = session
            .history()
            .futures(&session.branch_head().unwrap())
            .unwrap();
        assert!(offers[0].to_wire().is_err());
        set_y(&session, bolt, 20);
        set_y(&session, bolt, 3);
        set_y(&session, bolt, 4);
        undo(&session);
        undo(&session);
        assert_eq!(head_y(&session, bolt), 20);
        redo(&session);
        assert_eq!(head_y(&session, bolt), 3);
        let lines = session.history().lines().unwrap();
        assert_eq!(lines.len(), 2);
        session.branches().switch(MAIN).unwrap();
        match close {
            "adopt" => {
                gesture.adopt(None).unwrap();
            }
            "cancel" => gesture.cancel().unwrap(),
            _ => drop(gesture),
        }
        assert!(session.history().lines().unwrap().is_empty(), "{close}");
        for line in lines {
            assert!(session.branches().switch(line.line()).is_err());
        }
        if close == "adopt" {
            assert_eq!(head_y(&session, bolt), 3);
            undo(&session);
            assert_eq!(session.branch_head().unwrap().head(), before.head());
            redo(&session);
            assert_eq!(head_y(&session, bolt), 3);
        } else {
            assert_eq!(session.branch_head().unwrap(), before);
            assert_eq!(head_y(&session, bolt), 0);
        }
    }
}

#[test]
fn repeated_gestures_never_displace_published_history_even_at_capacity() {
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let bolt = bolt(&session);
    set_y(&session, bolt, 1);
    undo(&session);
    let kept = session.history().lines().unwrap();
    assert_eq!(kept.len(), 1);
    redo(&session);
    for i in 1..=262 {
        let gesture = session.begin_gesture().unwrap();
        session
            .branches()
            .switch(gesture.current_branch().unwrap())
            .unwrap();
        set_y(&session, bolt, -i);
        undo(&session);
        set_y(&session, bolt, i + 1);
        session.branches().switch(MAIN).unwrap();
        if i % 2 == 0 {
            gesture.adopt(None).unwrap();
        } else {
            gesture.cancel().unwrap();
        }
        assert_eq!(session.history().lines().unwrap(), kept);
    }
    session.history().checkout(kept[0].line()).unwrap();
    assert_eq!(head_y(&session, bolt), 1);
    session.branches().switch(MAIN).unwrap();
    undo(&session);
    assert_eq!(head_y(&session, bolt), 261);
    redo(&session);
    assert_eq!(head_y(&session, bolt), 263);
}

#[test]
fn recovery_discards_flushed_gesture_futures_with_the_abandoned_gesture() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let editor = principal(&home, "editor", EDITOR);
    let session = home.session(editor).unwrap();
    let bolt = bolt(&session);
    let gesture = session.begin_gesture().unwrap();
    session
        .branches()
        .switch(gesture.current_branch().unwrap())
        .unwrap();
    set_y(&session, bolt, 2);
    undo(&session);
    let line = session.history().lines().unwrap()[0].line();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    std::mem::forget(gesture);
    drop((home, session));
    disk.crash();
    let home = open_on(RamMedia::new(&disk), config());
    let session = home.session(editor).unwrap();
    assert!(session.history().lines().unwrap().is_empty());
    assert!(session.branches().switch(line).is_err());
    assert_eq!(head_y(&session, bolt), 0);
}
