//! Restoring one home to earlier points while its authority keeps moving.
//!
//! People, groups, allows, denials, delegations and emergency grants change
//! on MAIN and on its forks, step-ups are spent, forks are clamped and
//! deleted, and the home restarts and loses power, all while an archive
//! follows it at its own pace. Children are restored from any archived
//! point under every decision about the access withdrawn since.
//!
//! The oracle never computes a right. It records what each person could do
//! on every branch after each step, read through ordinary views, and which
//! step-ups the home still took. A child is then held to what was seen at
//! its point and at the archive's end.

mod access;
mod authority;
mod restored;
mod world;

use std::cell::RefCell;

use dst_court::{Matrix, Trace};

use super::coverage::Coverage;
use super::matrix_run::run_matrix;
use world::World;

pub const MATRIX: Matrix = Matrix::new(
    "no_restored_child_opens_access_withdrawn_unacknowledged",
    400,
    90,
);

fn simulate(seed: u64, steps: usize, trace: &mut Trace) -> Coverage {
    let mut world = World::new(seed, trace);
    for step in 0..steps {
        world.step(step, trace);
    }
    world.coverage
}

#[test]
fn no_restored_child_opens_access_withdrawn_unacknowledged() {
    let coverage = RefCell::new(Coverage::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        coverage.borrow_mut().absorb(simulate(seed, steps, trace));
    });
    coverage.into_inner().covers(&[
        "crash under a step",
        "restart",
        "power loss",
        "undo left authority alone",
        "fork clamped",
        "fork left an emergency denial behind",
        "branch deleted",
        "archive lagged",
        "refuse: published",
        "refuse: withheld",
        "apply: published",
        "apply: withheld",
        "acknowledge: published",
        "acknowledge: withheld",
        "acknowledged a loss",
        "applied a loss and still opened something",
        "applied a loss on a fork",
        "restored a branch deleted since",
        "lost access before a branch was deleted",
        "applied a later spend",
        "accepted a later spend by acknowledgement",
        "restore lost power before publishing",
        "restore lost power after publishing",
        "child reopened",
    ]);
}
