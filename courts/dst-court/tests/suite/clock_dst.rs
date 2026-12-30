//! Adversarial clock operations over a governed home: the reader sees a
//! sealed item only through expiring grants and break-glass elevations
//! while the wall clock steps forward and back, the home closes or
//! crashes with the clock set back before it reopens, and writes begin
//! under a grant that lapses before their commit fence.
//!
//! After every step: the home's authority clock never reads earlier than
//! any instant it was observed at while it stays open or across a close,
//! nor, across a crash, earlier than the last instant a durable write
//! carried, so a lapsed grant or elevation never resurrects; the reader sees the sealed item exactly
//! while some grant or elevation the model installed is unexpired at that
//! clock, through a fresh read and a fresh pin alike. While the wall is
//! below the durable floor, elevations and delayed writes must refuse
//! with REL_TIME_UNAVAILABLE. Otherwise a delayed write lands exactly
//! when its grant still stood at the fence.
//!
//! The home latches what it observed in memory while open, and durably
//! only with a write, a checkpoint or a clean close: reads write nothing.
//! So a crash with no durable write since a lapse, followed by a wall
//! clock set back into the lapsed window, is the `Clock` provider's to
//! rule out (a clock that never steps back across a restart); the home
//! certifies every lapse it carried durably.

mod ops;
mod world;

use dst_court::{Matrix, Rng, Trace};
use worth_query_host::{Acted, Run};

use super::governed_home::Edit;

use super::matrix_run::run_matrix;
use ops::{Applied, Op};
use world::World;

pub const MATRIX: Matrix = Matrix::new("clock_dst", 24, 80);

#[test]
fn clock_dst() {
    run_matrix(&MATRIX, simulate);
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let mut world = World::create();
    let mut windows: Vec<i64> = Vec::new();
    let mut observed = world.now();
    // The latest instant a durable write or a close carried.
    let mut durable = observed;
    for step in 0..steps {
        let op = Op::draw(&mut rng);
        trace.op(step, op);
        // Delayed first durably installs a one-second grant at the
        // observed instant, even when the subsequent write is refused.
        if matches!(op, Op::Delayed { .. }) {
            durable = observed;
        }
        let result = ops::apply(&mut world, op, step);
        // A late write advances the wall inside its transaction. Judge
        // rollback at the fence, after that advance.
        let wall = world.clock.now_micros();
        let rolled_back = wall < durable;
        let now = world.now();
        trace.note(format!(
            "wall {wall}, home clock {now}, observed {observed}, durable {durable}"
        ));
        let floor = match op {
            Op::Restart { crash: true, .. } => durable,
            _ => observed,
        };
        assert!(
            now >= floor,
            "monotone authority clock: {op} took the home clock from {floor} back to {now}"
        );
        observed = now;
        let applied = if rolled_back && matches!(op, Op::Delayed { .. } | Op::Elevate { .. }) {
            let Err(error) = result else {
                panic!("{op} did not refuse below the covered clock floor");
            };
            assert_eq!(error.spec().code, "REL_TIME_UNAVAILABLE", "{op}");
            Applied::Nothing
        } else {
            result.unwrap_or_else(|error| panic!("{op} refused: {}", error.spec().code))
        };
        match applied {
            Applied::Until(until) => {
                windows.push(until);
                durable = now;
            }
            Applied::Delayed {
                late,
                landed,
                before,
                after,
            } => {
                durable = if landed { after } else { before };
                // Granted for one second from `before`; nothing moves the
                // clock after the write's own step, so `after` is the
                // instant its fence decided at.
                let stood = after < before + ops::SECOND as i64;
                trace.note(format!("delayed late={late} landed={landed} stood={stood}"));
                assert_eq!(stood, !late, "a late write's clock passes its grant");
                assert!(
                    !(late && landed),
                    "a write whose grant lapsed before its fence landed"
                );
                assert!(
                    landed || late,
                    "a write whose grant stood at its fence was refused"
                );
            }
            Applied::Nothing if matches!(op, Op::Write | Op::Restart { crash: false, .. }) => {
                durable = now;
            }
            Applied::Nothing => {}
        }
        let expected = windows.iter().any(|until| *until > now);
        let (seen, pinned) = (world.reader_sees(), ops::pinned_sees(&world).expect("pins"));
        assert_eq!(
            (seen, pinned),
            (expected, expected),
            "lapse: the reader sees the sealed item (read, pin) = {:?} at {now}, windows {windows:?}",
            (seen, pinned)
        );
    }
}

/// Whether the writer's write of the open item is refused now, as a row
/// out of its `Write` reach (what its lapsed grant held); any other
/// refusal fails the test.
fn rewrite_refused(world: &World) -> bool {
    let session = world.home().session(world.writer).expect("a session opens");
    let open = world.open;
    let written = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.set(open, super::governed_home::Item::AMOUNT, 4)
        })
        .and_then(Acted::executed);
    match &written {
        Ok(_) => false,
        Err(worth_query_host::Error::Authz(refused)) => {
            let missing = matches!(
                **refused,
                worth_authz::Error::RowsOutOfReach {
                    ability: worth_authz::Ability::Write,
                    unreachable: 1,
                    ..
                }
            );
            missing || panic!("refused for another reason: {written:?}")
        }
        Err(_) => panic!("refused for another reason: {written:?}"),
    }
}

/// A world whose writer's grant lapsed at a refused commit fence.
fn lapsed() -> World {
    let mut world = World::create();
    let refused = ops::apply(&mut world, Op::Delayed { late: true }, 0).expect("runs");
    assert!(matches!(refused, Applied::Delayed { landed: false, .. }));
    world
}

/// A write refused at its fence because its grant lapsed latches the lapse
/// for as long as the home stays open: a wall clock set back into the
/// grant's window does not admit the same write again.
#[test]
fn a_write_refused_at_its_fence_stays_refused_while_open_with_the_clock_set_back() {
    let mut world = lapsed();
    let back = Op::Back {
        micros: 3 * ops::SECOND,
    };
    ops::apply(&mut world, back, 1).expect("steps back");
    assert!(rewrite_refused(&world), "the lapsed grant resurrected");
}

/// Once a durable write or a clean close carried the lapse, neither a crash
/// nor a wall clock set back into the grant's window resurrects it.
#[test]
fn a_lapse_carried_durably_stays_across_a_crash_with_the_clock_set_back() {
    let back = 3 * ops::SECOND;
    let carriers = [
        Op::Write,
        Op::Restart {
            crash: false,
            back: 0,
        },
    ];
    for carrier in carriers {
        let mut world = lapsed();
        ops::apply(&mut world, carrier, 1).expect("carries the clock");
        ops::apply(&mut world, Op::Restart { crash: true, back }, 2).expect("reopens");
        assert!(
            rewrite_refused(&world),
            "the lapsed grant resurrected after {carrier} and a crash"
        );
    }
}
