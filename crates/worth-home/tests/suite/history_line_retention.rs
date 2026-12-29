//! Retiring history lines: overlapping passes that each spare their own
//! line never leave fewer lines than retention asks for, because the
//! deletion counts the lines again on the root it publishes onto.

use worth_home::{ForkNote, Home, LineRetirement};
use worth_id::BranchId;
use worth_relational::{DurabilityPolicy, Error, MAIN};
use worth_store::{RamDisk, RamMedia};

use super::fixture::{self, home, label};

/// Commits on `branch` and undoes it, answering the line that keeps the
/// commit.
fn undone_line(home: &Home, branch: BranchId, name: &str) -> BranchId {
    home.act(branch, |tx| {
        label(tx, name, 1);
        Ok(())
    })
    .unwrap();
    let (_, line) = home
        .undo_keeping(&home.expected_head(branch).unwrap(), None)
        .unwrap();
    line.expect("the undo keeps its future")
}

fn recorded(home: &Home) -> Vec<BranchId> {
    let lines = home.home_records().unwrap().history_lines().unwrap();
    lines.iter().map(|line| line.line()).collect()
}

/// Two undos on separate branches, each having listed both lines.
fn overlapping(home: &Home) -> (BranchId, BranchId) {
    let other = (home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)).unwrap();
    let (first, second) = (
        undone_line(home, MAIN, "first"),
        undone_line(home, other, "second"),
    );
    assert_eq!(recorded(home), [first, second]);
    (first, second)
}

#[test]
fn passes_that_spare_different_lines_leave_the_retained_count_standing() {
    let home = home();
    let (first, second) = overlapping(&home);
    // The first undo's pass spares `first`; the second's spares `second`.
    // Both found one line too many before either deleted.
    let retired = home.retire_history_line(second, 1).unwrap();
    assert_eq!(retired, LineRetirement::Retired);
    let late = home.retire_history_line(first, 1).unwrap();
    assert_eq!(late, LineRetirement::WithinRetention);
    assert_eq!(recorded(&home), [first]);
    home.branch(first).unwrap();
    let records = home.home_records().unwrap();
    assert!(
        !records.truncated(first).unwrap(),
        "a kept line is no boundary"
    );
    assert!(records.truncated(second).unwrap());
    assert!(matches!(
        home.branch(second),
        Err(Error::UnknownBranch(gone)) if gone == second
    ));
}

#[test]
fn a_line_another_pass_retired_is_reported_gone_and_costs_no_other_line() {
    let home = home();
    let (first, second) = overlapping(&home);
    for answer in [LineRetirement::Retired, LineRetirement::AlreadyGone] {
        assert_eq!(home.retire_history_line(first, 1).unwrap(), answer);
        assert_eq!(recorded(&home), [second]);
    }
}

#[test]
fn a_retirement_and_the_line_it_spared_survive_a_reopen() {
    let disk = RamDisk::new();
    let clock = fixture::clock();
    let home = fixture::open(&disk, fixture::schema(), &clock);
    let (first, second) = overlapping(&home);
    home.retire_history_line(second, 1).unwrap();
    home.retire_history_line(first, 1).unwrap();
    drop(home);
    let (reopened, _) = Home::open(
        RamMedia::new(&disk),
        fixture::schema(),
        fixture::config(&clock),
    )
    .unwrap();
    assert_eq!(recorded(&reopened), [first]);
    assert!(reopened.home_records().unwrap().truncated(second).unwrap());
}

#[test]
fn cancelling_one_gesture_forgets_its_entire_history_without_truncating_other_lines() {
    let home = home();
    let other = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let published = undone_line(&home, MAIN, "published");
    let independent = undone_line(&home, other, "independent");
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    let first = undone_line(&home, gesture, "gesture");
    let child = undone_line(&home, first, "child");
    assert_eq!(
        home.retire_history_line(first, 1).unwrap(),
        LineRetirement::HasDescendants
    );
    home.cancel_gesture(gesture).unwrap();
    assert_eq!(recorded(&home), [published, independent]);
    for line in [first, child] {
        assert!(matches!(home.branch(line), Err(Error::UnknownBranch(gone)) if gone == line));
        assert!(!home.home_records().unwrap().truncated(line).unwrap());
    }
}
