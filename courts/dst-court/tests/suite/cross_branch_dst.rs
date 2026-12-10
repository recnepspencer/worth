//! The cross-branch authority oracle over generated multi-branch
//! histories: an administrator writes items in three scopes on forked
//! branches, some veiled from the merger for reading or writing, and the
//! merger merges (fast-forwarding where it can), cherry-picks and reverts
//! between them. Every gesture is judged by Source-Read Non-Exfiltration
//! and Target-Write Confinement ([`gesture`]) against the generator's own
//! authority model and facts read independently through views.
//!
//! The matrix as a whole must both land and refuse each kind of gesture,
//! so neither law passes vacuously.

mod facts;
mod gesture;
mod ops;
mod world;

use std::cell::RefCell;

use dst_court::{Matrix, Rng, Trace};

use super::matrix_run::run_matrix;
use gesture::{Tally, KINDS};
use ops::Op;
use world::World;

pub const MATRIX: Matrix = Matrix::new("cross_branch_dst", 16, 140);

#[test]
fn cross_branch_dst() {
    let tally = RefCell::new(Tally::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        simulate(seed, steps, trace, &mut tally.borrow_mut());
    });
    let tally = tally.into_inner();
    eprintln!("cross_branch_dst gestures: {tally:?}");
    if std::env::var("WORTH_DST_SEED").is_err() {
        assert!(
            tally.links > 0,
            "the matrix must land a link edge: {tally:?}"
        );
        for (kind, name) in KINDS.iter().enumerate() {
            assert!(
                tally.landed[kind] > 0 && tally.refused[kind] > 0,
                "the matrix must land and refuse a {name}: {tally:?}"
            );
        }
    }
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace, tally: &mut Tally) {
    let mut rng = Rng::new(seed);
    let mut world = World::create();
    for step in 0..steps {
        let op = Op::draw(&mut rng);
        trace.op(step, op);
        match op {
            Op::Gesture(gesture) => gesture::judge(&world, gesture, tally, trace)
                .unwrap_or_else(|cause| panic!("{cause}")),
            write => {
                let refused = ops::write(&mut world, write);
                trace.note(format!("refused {refused:?}"));
            }
        }
    }
}
