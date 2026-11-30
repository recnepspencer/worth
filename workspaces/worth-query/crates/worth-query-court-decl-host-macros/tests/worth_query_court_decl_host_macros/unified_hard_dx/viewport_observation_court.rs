//! A live viewport delivers edits to the columns it reads and cuts off edits to
//! columns it does not, while the Home's commit watch reports both.
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use worth_foundational::facade::CanonicalDate;
use worth_query_decl::facade::application_identity::ApplicationIdentityNamespace;
use worth_query_decl::facade::{worth_query_identity_namespace, WorthQuery, WorthQueryRow};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::primary_graph::ObservationPolicy;

use super::actions::RescheduleTask;
use super::courts::temp_home_path;
use super::desktop_workspace::support::{borrowed, open, retire, set};
use super::schema::*;

const SLOT_ROW_NS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("daymark.unified.task-slot-row.v1");
const SLOTS_NS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("daymark.unified.live-task-slots.v1");

/// Where each task sits on the calendar, and nothing else about it.
#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = DaymarkSchema, root = Task, namespace = SLOT_ROW_NS)]
pub struct TaskSlotRow {
    #[worth_query(field = TaskKey)]
    pub task_key: u64,
    #[worth_query(field = DueDate)]
    pub due_date: Option<CanonicalDate>,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = DaymarkSchema,
    context = DaymarkContext,
    namespace = SLOTS_NS,
    result = TaskSlotRow,
    root = Task,
    scope = ProjectKey,
    root_path(Contains),
    order_by(TaskSlotRow::task_key(), Ascending),
    live = whole_result,
    limits = 64,
)]
pub struct LiveTaskSlots {
    #[worth_query(scope)]
    pub project: u64,
}

fn notified(commits: &Receiver<()>) {
    commits
        .recv_timeout(Duration::from_secs(10))
        .expect("the commit watch fires after the commit");
}

fn follow_task_slots(directory: Option<&Path>) {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(directory, &clock);
    let (tx, commits) = channel();
    let watch = home
        .on_commit(move || tx.send(()).unwrap_or_default())
        .unwrap();
    let session = borrowed(&home, &clock);
    let slots = || LiveTaskSlots { project: 1 };
    let observe = |policy| session.live().observe(policy);
    let mut viewport = observe(ObservationPolicy::meaningful_change())
        .subscribe(slots())
        .unwrap();
    let mut every_commit = observe(ObservationPolicy::visited())
        .subscribe(slots())
        .unwrap();
    let mut parked = observe(ObservationPolicy::visited())
        .subscribe_owned(slots())
        .unwrap();
    let opened = viewport.current().unwrap().to_vec();

    session.run(set(1, "DONE")).unwrap();
    notified(&commits);
    assert!(
        viewport.refresh(&session).unwrap().is_none(),
        "no slot moved"
    );
    assert_eq!(viewport.current().unwrap(), opened);
    assert_eq!(every_commit.refresh(&session).unwrap().unwrap(), opened);
    assert_eq!(parked.refresh(&session).unwrap().unwrap(), opened);

    let moved = CanonicalDate::parse_iso("2026-12-24").unwrap();
    session
        .run(RescheduleTask {
            task: 1,
            due_date: Some(moved),
        })
        .unwrap();
    notified(&commits);
    let mut expected = opened;
    expected
        .iter_mut()
        .find(|slot| slot.task_key == 1)
        .unwrap()
        .due_date = Some(moved);
    assert_eq!(viewport.refresh(&session).unwrap().unwrap(), expected);
    assert_eq!(every_commit.refresh(&session).unwrap().unwrap(), expected);
    assert_eq!(parked.refresh(&session).unwrap().unwrap(), expected);
    assert!(viewport.refresh(&session).unwrap().is_none());
    assert!(every_commit.refresh(&session).unwrap().is_none());

    drop((viewport, every_commit, parked, session, watch));
    retire(home);
}

#[test]
fn a_memory_viewport_skips_unread_columns_the_commit_watch_reports() {
    follow_task_slots(None);
}

#[test]
fn a_directory_viewport_skips_unread_columns_the_commit_watch_reports() {
    let path = temp_home_path("viewport-observation");
    follow_task_slots(Some(&path));
    std::fs::remove_dir_all(path).unwrap();
}
