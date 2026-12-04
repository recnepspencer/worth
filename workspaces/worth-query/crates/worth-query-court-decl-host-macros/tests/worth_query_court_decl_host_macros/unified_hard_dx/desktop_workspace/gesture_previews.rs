//! A gesture's live preview detaches when the gesture settles, so nothing has
//! to be closed first, and refuses as closed afterwards.
use std::path::Path;

use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock, OwnedPreviewSubscription,
    OwnedWorkspaceGesture, WorkspaceGestureAdoptDenial, WorthQueryTypedLiveRefreshDenial,
};

use super::super::courts::temp_home_path;
use super::super::program::DaymarkProgram;
use super::super::queries::LiveReadyTasks;
use super::super::schema::DaymarkSchema;
use super::support::{open, owned, retire, set, task_state, Owned};

type Gesture = OwnedWorkspaceGesture<DaymarkSchema, DaymarkProgram>;
type Preview = OwnedPreviewSubscription<DaymarkSchema, LiveReadyTasks>;

const _: fn() = || {
    fn assert_static<T: 'static>() {}
    assert_static::<Preview>();
};

/// A gesture whose fork closed task 1, with a preview that has seen it.
fn previewed(session: &Owned) -> (Gesture, Preview) {
    let gesture = session.begin_gesture("drag").unwrap();
    let mut preview = gesture
        .subscribe_preview(LiveReadyTasks {
            project: 1,
            priority: None,
            due_before: None,
        })
        .unwrap();
    let ready = |preview: &Preview| {
        let rows = preview.current().expect("the preview observes the fork");
        rows.iter().any(|task| task.task_key == 1)
    };
    assert!(ready(&preview));
    gesture.run(set(1, "DONE")).unwrap();
    assert!(preview.refresh(session).unwrap().is_some());
    assert!(!ready(&preview));
    assert_eq!(task_state(session, 1), "OPEN", "the gesture is isolated");
    (gesture, preview)
}

fn assert_closed(preview: &mut Preview, session: &Owned) {
    assert!(preview.current().is_none());
    for _ in 0..2 {
        assert!(matches!(
            preview.refresh(session),
            Err(WorthQueryTypedLiveRefreshDenial::PreviewClosed)
        ));
    }
}

fn adopt_with_an_open_preview(directory: Option<&Path>) {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(directory, &clock);
    let session = owned(&home, &clock);

    let (gesture, mut preview) = previewed(&session);
    gesture
        .adopt()
        .unwrap_or_else(|(_, denial)| panic!("an open preview blocks adopt: {denial:?}"));
    assert_closed(&mut preview, &session);
    assert_eq!(task_state(&session, 1), "DONE");
    preview.close().unwrap();

    // A Memory Home that adopted a preview does not retire yet.
    drop(session);
    if directory.is_some() {
        retire(home);
    }
}

fn abandon_with_open_previews(directory: Option<&Path>) {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(directory, &clock);
    let session = owned(&home, &clock);

    let (gesture, mut preview) = previewed(&session);
    drop(gesture);
    assert_closed(&mut preview, &session);
    assert_eq!(session.workspace().unsettled_gestures().unwrap().len(), 1);

    let (gesture, mut preview) = previewed(&session);
    gesture
        .cancel()
        .unwrap_or_else(|(_, denial)| panic!("an open preview blocks cancel: {denial:?}"));
    assert_closed(&mut preview, &session);
    assert_eq!(task_state(&session, 1), "OPEN");

    retire(home);
    assert!(preview.current().is_none());
    assert!(matches!(
        preview.refresh(&session),
        Err(WorthQueryTypedLiveRefreshDenial::HomeClosed)
    ));
}

#[test]
fn a_memory_gesture_adopts_over_its_open_preview() {
    adopt_with_an_open_preview(None);
}

#[test]
fn a_directory_gesture_adopts_over_its_open_preview() {
    let path = temp_home_path("workspace-gesture-preview-adopt");
    adopt_with_an_open_preview(Some(&path));
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_memory_gesture_abandons_over_its_open_previews_and_its_home_retires() {
    abandon_with_open_previews(None);
}

#[test]
fn a_directory_gesture_abandons_over_its_open_previews_and_its_home_retires() {
    let path = temp_home_path("workspace-gesture-preview-abandon");
    abandon_with_open_previews(Some(&path));
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_refused_adoption_keeps_the_preview_observing() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let session = owned(&home, &clock);
    let (gesture, mut preview) = previewed(&session);
    session
        .try_with_session(|call| call.run(set(3, "DONE")))
        .unwrap();

    let (gesture, denial) = gesture.adopt().expect_err("the parent head moved");
    assert!(matches!(
        denial,
        WorkspaceGestureAdoptDenial::ParentBranchAdvanced { .. }
    ));
    gesture.run(set(1, "OPEN")).unwrap();
    let rows = preview.refresh(&session).unwrap().unwrap();
    assert!(rows.iter().any(|task| task.task_key == 1));

    gesture
        .cancel()
        .unwrap_or_else(|(_, denial)| panic!("the gesture cancels: {denial:?}"));
    assert_closed(&mut preview, &session);
    drop(preview);
    retire(home);
}

#[test]
fn a_preview_detaches_when_its_gesture_is_adopted_on_another_thread() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let session = owned(&home, &clock);
    let (gesture, mut preview) = previewed(&session);
    let adopted = std::thread::spawn(move || gesture.adopt().map_err(|(_, denial)| denial));
    adopted
        .join()
        .unwrap()
        .expect("an open preview blocks adopting on another thread");
    assert_closed(&mut preview, &session);
    assert_eq!(task_state(&session, 1), "DONE");
}

#[test]
fn a_preview_can_move_and_its_gesture_cancels_while_the_view_is_still_held() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let session = owned(&home, &clock);
    let (gesture, preview) = previewed(&session);
    let (ready, wait_ready) = std::sync::mpsc::channel();
    let (settled, wait_settled) = std::sync::mpsc::channel();
    let reader = session.clone();
    let observer = std::thread::spawn(move || {
        let mut preview = preview;
        assert!(preview.current().is_some());
        ready.send(()).unwrap();
        wait_settled.recv().unwrap();
        assert_closed(&mut preview, &reader);
    });
    wait_ready.recv().unwrap();
    let discarded = gesture.cancel();
    settled.send(()).unwrap();
    observer.join().unwrap();
    discarded.unwrap_or_else(|(_, denial)| panic!("the view blocks discard: {denial:?}"));
    assert_eq!(task_state(&session, 1), "OPEN");
    retire(home);
}
