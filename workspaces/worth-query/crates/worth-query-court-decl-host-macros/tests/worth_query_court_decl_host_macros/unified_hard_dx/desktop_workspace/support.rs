//! Opening Daymark Homes and editing them through workspace gestures.
use std::path::Path;
use std::time::Duration;

use worth_query_host::facade::{
    admission::authenticated_principal::{
        WorthQueryAdmissionClock, WorthQueryLocalProcessPrincipal,
    },
    workspace::WorkspaceHeadReceipt,
    WorthQueryOwnedSession, DEFAULT_HOST_EXECUTION_POLICY,
};
use worth_query_host::{Home, HomeConfig, Session};

use super::super::actions::SetTaskState;
use super::super::courts::build_id;
use super::super::program::{
    owner_identity, seed, DaymarkProgram, DaymarkRuntime, HostAudience, LocalProcessMethod,
};
use super::super::queries::ReadTaskDetails;
use super::super::schema::DaymarkSchema;

pub(super) type DaymarkHome = Home<DaymarkProgram>;
pub(super) type Owned = WorthQueryOwnedSession<DaymarkSchema, DaymarkProgram>;

pub(super) fn config(
    clock: &WorthQueryAdmissionClock,
) -> HomeConfig<'static, DaymarkSchema, DaymarkProgram> {
    HomeConfig::new(build_id(), (DaymarkRuntime::new(),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed))
}

pub(super) fn open(directory: Option<&Path>, clock: &WorthQueryAdmissionClock) -> DaymarkHome {
    let config = config(clock);
    match directory {
        Some(path) => Home::open_directory(path, config),
        None => Home::open_memory(config),
    }
    .expect("the Daymark Home opens")
}

pub(super) fn owned(home: &DaymarkHome, clock: &WorthQueryAdmissionClock) -> Owned {
    borrowed(home, clock).into_owned()
}

pub(super) fn borrowed<'home>(
    home: &'home DaymarkHome,
    clock: &WorthQueryAdmissionClock,
) -> Session<'home, DaymarkProgram> {
    let principal = WorthQueryLocalProcessPrincipal::new(
        owner_identity(),
        HostAudience,
        LocalProcessMethod,
        Duration::from_secs(600),
    )
    .expect("finite local lifetime admits");
    home.local_session(principal, clock)
        .expect("the local process authenticates")
}

pub(super) fn set(task: u64, state: &str) -> SetTaskState {
    SetTaskState {
        task,
        state: state.to_owned(),
    }
}

/// The state of `task` at the session's current workspace head.
pub(super) fn task_state(session: &Owned, task: u64) -> String {
    session
        .try_with_session(|call| call.query(ReadTaskDetails { task }))
        .expect("the workspace head reads")[0]
        .state
        .clone()
}

/// One modal edit: fork, run, adopt. Returns the new workspace head.
pub(super) fn edit(session: &Owned, task: u64, state: &str) -> WorkspaceHeadReceipt {
    let gesture = session.begin_gesture("edit").expect("the gesture forks");
    gesture
        .run(set(task, state))
        .expect("the gesture edit commits");
    gesture
        .adopt()
        .unwrap_or_else(|(_, denial)| panic!("the gesture adopts: {denial:?}"))
}

pub(super) fn retire(home: DaymarkHome) {
    home.retire(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap_or_else(|refused| panic!("the Home retires: {:?}", refused.cause()));
}
