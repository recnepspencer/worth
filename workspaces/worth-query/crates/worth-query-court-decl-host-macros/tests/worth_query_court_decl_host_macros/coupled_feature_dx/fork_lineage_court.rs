//! What a branch derived is inherited by its forks: an edit inside a gesture
//! settles the sheet the parent cut, and so does each edit after its adoption.
use std::path::{Path, PathBuf};

use worth_query_host::facade::{WorthQueryHomeRetirement, DEFAULT_HOST_EXECUTION_POLICY};

use super::courts::{cut, cut_in, sheet, PANEL};
use super::panel::Resize;
use super::program::{PanelHome, WIDTH};
use super::schema::SheetView;
use super::Workshop;

fn temp_home(label: &str) -> PathBuf {
    let mut path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("panel-{label}"));
    path.set_extension(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&path);
    path
}

impl Workshop {
    /// Resizes the panel inside a gesture and adopts it, cutting inside the
    /// gesture only when asked.
    fn adopt_resize(&self, width: u64, cut_in_gesture: bool) {
        let session = self.session();
        let gesture = session.workspace().begin_gesture("resize").unwrap();
        {
            let fork = gesture.select_workspace_target();
            let panel = PANEL;
            fork.run(Resize { panel, width }).expect("the fork edits");
            if cut_in_gesture {
                assert_eq!(cut_in(self, &fork), 1, "the fork recuts the parent's sheet");
            }
        }
        let preview = gesture.complete();
        self.home
            .branches()
            .adopt_preview(preview)
            .expect("the gesture is adopted");
    }

    fn resize(&self, width: u64) {
        let panel = PANEL;
        self.session()
            .run(Resize { panel, width })
            .expect("the owner resizes the panel");
    }

    /// The panel keeps its one sheet, and its last cut settled that sheet.
    fn assert_recut(&self, width: u64) {
        let expected = SheetView {
            panel: PANEL,
            area: width * width,
            settled_drafts: 1,
        };
        assert_eq!(sheet(self), Some(expected));
    }
}

fn retire(home: PanelHome) {
    if let Err((_, stop)) =
        WorthQueryHomeRetirement::new(home).try_retire(DEFAULT_HOST_EXECUTION_POLICY)
    {
        panic!("the Home retires: {stop:?}");
    }
}

/// Runs `edit` on a workshop whose sheet was cut on the first branch.
fn over_a_cut_sheet(directory: Option<&Path>, edit: impl FnOnce(&Workshop)) {
    let workshop = Workshop::open_in(directory);
    assert_eq!(cut(&workshop), 1);
    assert_eq!(sheet(&workshop).unwrap().area, WIDTH * WIDTH);
    edit(&workshop);
    retire(workshop.home);
}

fn recuts_inside_each_gesture_and_after_its_adoption(workshop: &Workshop) {
    for width in [5, 7] {
        workshop.adopt_resize(width, true);
        workshop.assert_recut(width);
        workshop.resize(width + 1);
        assert_eq!(cut(workshop), 1);
        workshop.assert_recut(width + 1);
    }
}

/// The sheet is inherited through two forks that never cut it themselves.
fn recuts_only_after_two_adoptions(workshop: &Workshop) {
    workshop.adopt_resize(5, false);
    workshop.adopt_resize(6, false);
    assert_eq!(cut(workshop), 1);
    workshop.assert_recut(6);
}

#[test]
fn a_memory_fork_recuts_its_parents_sheet_in_the_gesture_and_after_adoption() {
    over_a_cut_sheet(None, recuts_inside_each_gesture_and_after_its_adoption);
}

#[test]
fn a_directory_fork_recuts_its_parents_sheet_in_the_gesture_and_after_adoption() {
    let path = temp_home("fork-lineage");
    over_a_cut_sheet(
        Some(&path),
        recuts_inside_each_gesture_and_after_its_adoption,
    );
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_memory_fork_of_a_fork_inherits_a_sheet_neither_fork_cut() {
    over_a_cut_sheet(None, recuts_only_after_two_adoptions);
}

#[test]
fn a_directory_fork_of_a_fork_inherits_a_sheet_neither_fork_cut() {
    let path = temp_home("fork-of-fork-lineage");
    over_a_cut_sheet(Some(&path), recuts_only_after_two_adoptions);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_reopened_home_recuts_a_sheet_its_adopted_branch_inherited() {
    let path = temp_home("reopened-fork-lineage");
    over_a_cut_sheet(Some(&path), |workshop| workshop.adopt_resize(5, false));
    let reopened = Workshop::open_in(Some(&path));
    assert_eq!(cut(&reopened), 1);
    reopened.assert_recut(5);
    retire(reopened.home);
    std::fs::remove_dir_all(path).unwrap();
}
