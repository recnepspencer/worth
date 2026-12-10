//! A workspace gesture's commits never sync the media; adopting it syncs
//! once; cancelling it leaves the parent untouched.

use worth_query_host::ReadAccess;

use super::fixture::{editor_home, part, Part};

#[test]
fn sixty_drag_commits_sync_nothing_and_adoption_syncs_once() {
    let (home, session) = editor_home();
    let (bolt, _) = session
        .batch()
        .unwrap()
        .run(|w| w.insert(part("bolt", 0, 0)))
        .unwrap();
    let gesture = session.begin_gesture().unwrap();
    let before = home.media_counters();
    for x in 1..=60 {
        gesture.batch().run(|w| w.set(bolt, Part::X, x)).unwrap();
    }
    let dragged = home.media_counters().since(&before);
    assert_eq!(dragged.syncs(), 0, "{dragged:?}");
    assert_eq!(
        gesture
            .read(bolt)
            .unwrap()
            .value(Part::X)
            .unwrap()
            .present(),
        Some(60)
    );
    assert_eq!(
        session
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
        .batch()
        .unwrap()
        .run(|w| w.insert(part("bolt", 0, 0)))
        .unwrap();
    let gesture = session.begin_gesture().unwrap();
    gesture.batch().run(|w| w.set(bolt, Part::X, 5)).unwrap();
    gesture.cancel().unwrap();
    {
        let dropped = session.begin_gesture().unwrap();
        dropped.batch().run(|w| w.set(bolt, Part::X, 6)).unwrap();
    }
    assert_eq!(
        session
            .read(bolt)
            .unwrap()
            .value(Part::X)
            .unwrap()
            .present(),
        Some(0)
    );
    assert_eq!(home.census().unwrap().workspace_gestures, 0);
}
