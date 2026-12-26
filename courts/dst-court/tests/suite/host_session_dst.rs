//! A host session driven end to end: twin homes of one all-features
//! program run the same random interleaving of writes, refiles, flags,
//! deletes, grants, revocations, group membership, expiring and delegated
//! grants, clock steps, forks, feature writes, previewed merges, undos,
//! reverts, protections, keyed runs and their retirement, effects sent,
//! claimed and reconciled, schedule ticks, crashes and injected sync
//! faults. Bob's hidden writes differ between twins, including the costs
//! he writes on documents Alice can see.
//!
//! After every step four oracles judge it: Fresh-View Equivalence and the
//! Zero-Write Read-Only Law as alice's long-lived surfaces are read
//! ([`observe`]); Twin-World Non-Interference, by which alice observes the
//! same in both twins whatever the hidden writes; and Crash/Reopen &
//! Watermark Consistency at every crash and keyed run ([`crash`],
//! [`keyed`]). The matrix must land every operation ([`coverage`]).

mod coverage;
mod crash;
mod delivery;
mod gesture_interleavings;
mod hidden;
mod history_interleavings;
mod history_targets;
mod keyed;
mod landing_rewinds;
mod merge_pacing;
mod observe;
mod ops;
mod plan;
mod program;
mod readings_dst;
mod world;

use std::cell::RefCell;

use dst_court::{Matrix, Rng, Trace};
use worth_query_host::Clock;

use super::matrix_run::run_matrix;
use coverage::Tally;
use ops::{Answer, Op};
use plan::Plan;
use world::World;

pub const MATRIX: Matrix = Matrix::new("host_session_dst", 12, 80);

#[test]
fn host_session_dst() {
    let tally = RefCell::new(Tally::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        simulate(seed, steps, trace, &mut tally.borrow_mut());
    });
    tally.into_inner().floors();
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace, tally: &mut Tally) {
    let mut rng = Rng::new(seed);
    let mut twins = vec![World::create(), World::create()];
    assert_eq!(twins[0].ids, twins[1].ids, "twins are set up alike");
    let mut plan = Plan::default();
    let mut postures: [Option<observe::Last>; 2] = [None, None];
    for step in 0..steps {
        let op = Op::draw(&mut rng, &plan);
        trace.op(step, &op);
        let now = twins[0].clock.wall().expect("a wall clock").unix_micros();
        let answers = run(&mut twins, &plan, &op);
        assert!(
            answers[0].alike(&answers[1]),
            "twin non-interference: {op} answered {:?} and {:?}",
            answers[0],
            answers[1]
        );
        trace.note(format!("{:?}", answers[0]));
        tally.note(&op, &answers[0]);
        if matches!(op, Op::Crash | Op::Fault { .. }) {
            postures = [None, None];
        }
        plan.absorb(&op, &answers, now);
        let mut compare = |twins: &mut [World]| {
            let observed: Vec<_> = (twins.iter_mut().zip(postures.iter_mut()).enumerate())
                .map(|(twin, (world, last))| observe::observe(world, (&plan, twin), (&op, last)))
                .collect::<Result<_, _>>()
                .unwrap_or_else(|cause| panic!("{cause}"));
            assert_eq!(
                observed[0], observed[1],
                "twin non-interference: alice observed the hidden writes"
            );
        };
        if rng.chance(1, 2) {
            let hidden = hidden::Hidden::draw(&mut rng, &plan);
            trace.note(format!("hidden {hidden:?}"));
            let refused = hidden.apply(&mut twins, &plan, &mut compare).err();
            trace.note(format!(
                "refused {:?}",
                refused.map(|error| error.spec().code)
            ));
        }
        compare(&mut twins);
    }
}

/// Runs `op` in both twins; a crash replaces each world with its reopening.
fn run(twins: &mut Vec<World>, plan: &Plan, op: &Op) -> Vec<Answer> {
    if matches!(op, Op::Merge) {
        hidden::align_merge(twins, plan);
    }
    match *op {
        Op::Crash | Op::Fault { .. } => {
            let (worlds, answers) = (std::mem::take(twins).into_iter())
                .enumerate()
                .map(|(twin, world)| match *op {
                    Op::Fault { after, size } => crash::fault(world, (plan, twin), (after, size)),
                    _ => crash::crash(world, (plan, twin)),
                })
                .unzip();
            *twins = worlds;
            answers
        }
        _ => (twins.iter_mut().enumerate())
            .map(|(twin, world)| ops::apply(world, (plan, twin), op))
            .collect(),
    }
}
