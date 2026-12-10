//! A workspace gesture's commits never sync the media; adopting it syncs
//! once; cancelling it leaves the parent untouched.

use worth_query_host::{Acted, Run};

use super::fixture::{editor_home, part, Edit, Part};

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
    assert_eq!(
        gesture
            .pin()
            .unwrap()
            .read(bolt)
            .unwrap()
            .value(Part::X)
            .unwrap()
            .present(),
        Some(60)
    );
    assert_eq!(
        session
            .pin()
            .unwrap()
            .read(bolt)
            .unwrap()
            .value(Part::X)
            .unwrap()
            .present(),
        Some(0),
        "the parent does not see the drag yet"
    );
    let before = home.media_counters();
    gesture.adopt().unwrap();
    assert_eq!(home.media_counters().since(&before).syncs(), 1);
    assert_eq!(
        session
            .pin()
            .unwrap()
            .read(bolt)
            .unwrap()
            .value(Part::X)
            .unwrap()
            .present(),
        Some(60)
    );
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
    assert_eq!(
        session
            .pin()
            .unwrap()
            .read(bolt)
            .unwrap()
            .value(Part::X)
            .unwrap()
            .present(),
        Some(0)
    );
    assert_eq!(home.census().unwrap().workspace_gestures, 0);
}
