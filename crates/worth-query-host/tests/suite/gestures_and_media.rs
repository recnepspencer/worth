//! A workspace gesture's commits never sync the media; adopting it syncs
//! once; cancelling it leaves the parent untouched.

use worth_query_host::{Acted, Run};

use super::fixture::{editor_home, part, Edit, Part};

#[test]
fn gesture_cancelled_during_unrelated_unwind_keeps_the_home_writable() {
    let (home, session) = editor_home();
    let gesture = session.begin_gesture().unwrap();
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _gesture = gesture;
        panic!("abandon the drag");
    }));
    assert!(failed.is_err());
    assert_eq!(home.census().unwrap().workspace_gestures, 0);
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    drop(session);
    home.close().unwrap();
}

#[test]
fn sixty_drag_commits_sync_nothing_and_adoption_syncs_once() {
    let (home, session) = editor_home();
    let (bolt, _) = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    let gesture = session.begin_gesture().unwrap();
    let before = home.media_counters();
    for x in 1..=60 {
        gesture
            .act::<Edit, _>(Run::Fresh, gesture.principal(), None, |w| {
                w.set(bolt, Part::X, x)
            })
            .and_then(Acted::executed)
            .unwrap();
    }
    let dragged = home.media_counters().since(&before);
    assert_eq!(dragged.syncs(), 0, "{dragged:?}");
    assert_eq!(gesture.pin().unwrap().view(bolt).unwrap().x, 60);
    assert_eq!(
        session.pin().unwrap().view(bolt).unwrap().x,
        0,
        "the parent does not see the drag yet"
    );
    let before = home.media_counters();
    gesture.adopt().unwrap();
    assert_eq!(home.media_counters().since(&before).syncs(), 1);
    assert_eq!(session.pin().unwrap().view(bolt).unwrap().x, 60);
}

#[test]
fn cancelled_and_dropped_gestures_leave_the_parent_untouched() {
    let (home, session) = editor_home();
    let (bolt, _) = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    let gesture = session.begin_gesture().unwrap();
    gesture
        .act::<Edit, _>(Run::Fresh, gesture.principal(), None, |w| {
            w.set(bolt, Part::X, 5)
        })
        .and_then(Acted::executed)
        .unwrap();
    gesture.cancel().unwrap();
    {
        let dropped = session.begin_gesture().unwrap();
        dropped
            .act::<Edit, _>(Run::Fresh, dropped.principal(), None, |w| {
                w.set(bolt, Part::X, 6)
            })
            .and_then(Acted::executed)
            .unwrap();
    }
    assert_eq!(session.pin().unwrap().view(bolt).unwrap().x, 0);
    assert_eq!(home.census().unwrap().workspace_gestures, 0);
}
