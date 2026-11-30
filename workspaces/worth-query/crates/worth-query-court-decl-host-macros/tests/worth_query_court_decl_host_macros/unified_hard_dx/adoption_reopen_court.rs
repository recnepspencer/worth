//! Directory Home recovery preserves adopted roots and retained sibling provenance.
use std::error::Error;
use std::path::Path;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock, PreviewMode,
    WorthQueryHomeConfig, WorthQueryHomeOpenDisposition,
};

use super::actions::SetTaskState;
use super::courts::{build_id, temp_home_path};
use super::program::{owner, seed, DaymarkHome, DaymarkRuntime};
use super::queries::ReadTaskDetails;

#[test]
fn directory_reopens_after_checkpoint_and_preview_adoption() {
    let path = temp_home_path("checkpoint-preview-adoption");
    let clock = WorthQueryAdmissionClock::system();
    let open = |stage| open_home(&path, &clock, stage);
    let home = open("create Directory Home");
    adopt_task_state(&home, &clock, 1, "DONE");
    leave_edited_sibling(&home, &clock);
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let request = ExecutionRequest::serial(&serial);
    home.checkpoint(&request)
        .expect("checkpoint the current root and its sibling");

    adopt_task_state(&home, &clock, 3, "LATER");
    drop(home);

    let home = open("reopen with an adoption and close in the journal tail");
    assert_reopened_with_sibling(&home, &clock);
    assert_eq!(read_state(&home, &clock, 1), "DONE");
    assert_eq!(read_state(&home, &clock, 3), "LATER");
    adopt_task_state(&home, &clock, 3, "DONE");
    home.checkpoint(&request)
        .expect("checkpoint after closing the superseded roots");
    drop(home);

    let home = open("reopen with the closed roots in the checkpoint");
    assert_reopened_with_sibling(&home, &clock);
    assert_eq!(read_state(&home, &clock, 1), "DONE");
    assert_eq!(read_state(&home, &clock, 3), "DONE");
    drop(home);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn directory_reopens_when_closed_root_is_both_fork_source_and_publication_predecessor() {
    let path = temp_home_path("closed-root-publication-predecessor");
    let clock = WorthQueryAdmissionClock::system();
    let open = |stage| open_home(&path, &clock, stage);
    let home = open("create Directory Home");
    adopt_task_state(&home, &clock, 1, "DONE");
    leave_edited_sibling(&home, &clock);
    home.session(owner(&home, &clock))
        .run(SetTaskState {
            task: 1,
            state: "OPEN".to_owned(),
        })
        .expect("publish on the current root after the sibling fork");
    adopt_task_state(&home, &clock, 3, "LATER");
    drop(home);

    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let request = ExecutionRequest::serial(&serial);
    let home = open("reopen after closing the published root");
    assert_reopened_with_sibling(&home, &clock);
    assert_eq!(read_state(&home, &clock, 1), "OPEN");
    assert_eq!(read_state(&home, &clock, 3), "LATER");
    home.checkpoint(&request)
        .expect("checkpoint both historical roots of the closed branch");
    drop(home);

    let home = open("reopen with the closed branch history in the checkpoint");
    assert_reopened_with_sibling(&home, &clock);
    assert_eq!(read_state(&home, &clock, 1), "OPEN");
    assert_eq!(read_state(&home, &clock, 3), "LATER");
    drop(home);
    std::fs::remove_dir_all(path).unwrap();
}

fn open_home(path: &Path, clock: &WorthQueryAdmissionClock, stage: &str) -> DaymarkHome {
    DaymarkHome::open_directory(
        path,
        WorthQueryHomeConfig::new(build_id(), (DaymarkRuntime::new(),))
            .with_clock(clock.clone())
            .with_initial_state(|_, graph, installed| seed(graph, installed)),
    )
    .unwrap_or_else(|denial| match denial.home_refusal() {
        Some(refused) => {
            let mut cause: &dyn Error = refused;
            let mut details = vec![cause.to_string()];
            while let Some(source) = cause.source() {
                details.push(source.to_string());
                cause = source;
            }
            panic!("{stage}: {}", details.join("\n"));
        }
        None => panic!("{stage}: {denial}"),
    })
}

fn leave_edited_sibling(home: &DaymarkHome, clock: &WorthQueryAdmissionClock) {
    let sibling = home
        .fork_preview("Separate edit", PreviewMode::RelationalOnly)
        .expect("fork a sibling before the second adoption");
    home.session(owner(home, clock))
        .on_branch(sibling.branch().unwrap())
        .run(SetTaskState {
            task: 1,
            state: "LATER".to_owned(),
        })
        .expect("commit on the sibling");
}

fn assert_reopened_with_sibling(home: &DaymarkHome, clock: &WorthQueryAdmissionClock) {
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    let inventory = home
        .branches()
        .installed_product_branches(&home.session(owner(home, clock)))
        .unwrap();
    assert_eq!(
        inventory.branches().len(),
        2,
        "the active root and its sibling"
    );
}

fn read_state(home: &DaymarkHome, clock: &WorthQueryAdmissionClock, task: u64) -> String {
    home.session(owner(home, clock))
        .query(ReadTaskDetails { task })
        .unwrap()
        .remove(0)
        .state
}

fn adopt_task_state(home: &DaymarkHome, clock: &WorthQueryAdmissionClock, task: u64, state: &str) {
    let preview = home
        .fork_preview("Edit task", PreviewMode::RelationalOnly)
        .expect("fork a preview");
    home.session(owner(home, clock))
        .on_branch(preview.branch().unwrap())
        .run(SetTaskState {
            task,
            state: state.to_owned(),
        })
        .expect("commit on the preview");
    let previous = home.adopt_preview(preview).expect("adopt the preview root");
    home.close_branch(previous)
        .expect("close the superseded root");
}
