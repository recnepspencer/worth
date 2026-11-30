//! A `'static` owned session lends its full Home: workspace, previews and
//! gestures work without a Home borrow. A live gesture keeps the Home from
//! retiring; once it settles the Home retires and the session refuses as
//! closed.
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    primary_graph::{WorthQueryHomeRetirementDenial, WorthQueryHomeRetirementOwner},
    workspace::SessionWorkspaceDenial,
    HomeWorldAccessDenial, OwnedWorkspaceGesture, PreviewMode, WorthQueryApplicationHomeClosePhase,
    WorthQueryHomeRetirementDenialCause, WorthQueryHomeRetirementStop,
    WorthQueryOwnedSessionDenial, DEFAULT_HOST_EXECUTION_POLICY,
};

use super::super::courts::temp_home_path;
use super::super::program::DaymarkProgram;
use super::super::queries::LiveReadyTasks;
use super::super::schema::DaymarkSchema;
use super::support::{borrowed, open, owned, set, task_state};

fn assert_program_runtime_busy(stop: &WorthQueryHomeRetirementStop) {
    assert!(matches!(
        stop,
        WorthQueryHomeRetirementStop::Close {
            phase: WorthQueryApplicationHomeClosePhase::QueryAdmission,
            cause: WorthQueryHomeRetirementDenialCause::Query(cause),
        } if matches!(cause.as_ref(), WorthQueryHomeRetirementDenial::Busy(
            WorthQueryHomeRetirementOwner::ProgramRuntime
        ))
    ));
}

#[test]
fn a_session_funds_world_access_on_its_own_home_only() {
    let clock = WorthQueryAdmissionClock::system();
    let (home, other) = (open(None, &clock), open(None, &clock));
    let session = owned(&home, &clock);
    session
        .with_session(|call| {
            let branches = home.branches().installed_product_branches(call).unwrap();
            assert_eq!(branches.branches().len(), 1);
            assert!(matches!(
                other.branches().installed_product_branches(call),
                Err(HomeWorldAccessDenial::ForeignSession)
            ));
        })
        .unwrap();
}

#[test]
fn a_lent_owned_call_holds_the_home_until_the_call_returns() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let session = owned(&home, &clock);
    let expected = borrowed(&home, &clock).branch();

    let refused = session
        .with_session(|call| {
            assert_eq!(call.branch(), expected);
            home.retire(DEFAULT_HOST_EXECUTION_POLICY)
                .expect_err("the lent call still holds the Home")
        })
        .unwrap();
    assert_program_runtime_busy(refused.cause());
    refused
        .retry(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap_or_else(|refused| {
            panic!(
                "the Home retires when the call returns: {:?}",
                refused.cause()
            )
        });
    assert!(matches!(
        session.workspace().unsettled_gestures(),
        Err(SessionWorkspaceDenial::HomeClosed)
    ));
}

const _: fn() = || {
    fn assert_static_send_sync<T: Send + Sync + 'static>() {}
    assert_static_send_sync::<OwnedWorkspaceGesture<DaymarkSchema, DaymarkProgram>>();
};

#[test]
fn an_owned_session_lends_its_home_and_a_live_gesture_holds_retirement() {
    let path = temp_home_path("workspace-owned-custody");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(Some(&path), &clock);
    let session = owned(&home, &clock);

    assert!(session.workspace().unsettled_gestures().unwrap().is_empty());
    session
        .with_session(|call| {
            let preview = call
                .fork_preview("look", PreviewMode::RelationalOnly)
                .expect("an owned session forks a preview of its own Home");
            let live = call
                .subscribe_preview(
                    &preview,
                    LiveReadyTasks {
                        project: 1,
                        priority: None,
                        due_before: None,
                    },
                )
                .expect("an owned session subscribes to its preview");
            assert!(live.current().is_some());
            drop(live);
            if let Err(failure) = call.discard_preview(preview) {
                panic!("the preview discards: {:?}", failure.denial());
            }
        })
        .expect("the Home is open");

    let gesture = session
        .begin_gesture("sketch")
        .expect("an owned session forks a gesture");
    gesture.run(set(1, "DONE")).unwrap();
    assert_eq!(task_state(&session, 1), "OPEN", "the gesture is isolated");

    let refused = home
        .retire(DEFAULT_HOST_EXECUTION_POLICY)
        .expect_err("a live gesture holds the Home");
    assert_program_runtime_busy(refused.cause());
    assert_eq!(
        session.workspace().unsettled_gestures().unwrap().len(),
        1,
        "the refusal resumed custody of the live gesture"
    );

    gesture
        .cancel()
        .unwrap_or_else(|(_, denial)| panic!("the gesture cancels: {denial:?}"));
    refused
        .retry(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap_or_else(|refused| panic!("the settled Home retires: {:?}", refused.cause()));

    assert!(!session.is_attached());
    assert!(matches!(
        session.workspace().unsettled_gestures(),
        Err(SessionWorkspaceDenial::HomeClosed)
    ));
    assert!(matches!(
        session.begin_gesture("late"),
        Err(SessionWorkspaceDenial::HomeClosed)
    ));
    assert!(matches!(
        session.try_with_session(|call| call.run(set(2, "DONE"))),
        Err(WorthQueryOwnedSessionDenial::HomeClosed)
    ));
    std::fs::remove_dir_all(path).unwrap();
}
