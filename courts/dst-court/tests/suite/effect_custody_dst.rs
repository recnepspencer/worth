//! Effect custody between one home and an unreliable provider.
//!
//! Requests for the same few operations arrive with commits and without
//! them, on MAIN and on previews, and are undone, redone, merged and
//! deleted while their sends are delayed, rejected, cut off by a power
//! loss or answered too late. The provider keeps its own record, and the
//! ledger is judged against that record: at an honest provider each
//! operation executes at most once, a withdrawn send never executes, and
//! whatever is still wanted once the network heals was carried out.
//!
//! A provider that claims an earlier send is closed while it is still
//! queued breaks that guarantee. The second matrix shows it does, only
//! for the operations it lied about.

mod oracle;
mod provider;
mod world;

use std::cell::RefCell;

use dst_court::{Matrix, Trace};

use super::coverage::Coverage;
use super::matrix_run::run_matrix;
use world::World;

pub const MATRIX: Matrix = Matrix::new("honest_provider_executes_each_operation_once", 256, 160);
pub const LYING: Matrix = Matrix::new("lying_provider_breaks_only_its_own_operations", 64, 160);

fn simulate(seed: u64, steps: usize, lies: bool, trace: &mut Trace) -> Coverage {
    let mut world = World::new(seed, lies);
    for step in 0..steps {
        world.step(step, trace);
        world.check(trace);
    }
    world.settle(steps, trace);
    world.check_settled(trace);
    world.tally.absorb(world.network.take_tally());
    world.tally
}

#[test]
fn honest_provider_executes_each_operation_once() {
    let tally = RefCell::new(Coverage::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        tally
            .borrow_mut()
            .absorb(simulate(seed, steps, false, trace));
    });
    let tally = tally.into_inner();
    tally.covers(&[
        "resend by the same owner",
        "send by a later owner",
        "closed send arrived late",
        "reply after the lease",
        "answer after the lease",
        "power loss after a send",
        "power loss after a question",
        "crash under a step",
        "undo",
        "undo withdrew a closed send",
        "undo refused over a sent effect",
        "redo",
        "preview merged",
        "preview deleted with its effects",
        "completion reported",
        "false completion disputed",
        "questions resumed",
        "its sends are exhausted",
        "it was rejected",
        "it completed",
    ]);
    assert!(!tally.reached("double execution"));
}

#[test]
fn lying_provider_breaks_only_its_own_operations() {
    let tally = RefCell::new(Coverage::default());
    run_matrix(&LYING, |seed, steps, trace| {
        tally
            .borrow_mut()
            .absorb(simulate(seed, steps, true, trace));
    });
    tally
        .into_inner()
        .covers(&["double execution", "lie exposed by a completion"]);
}
