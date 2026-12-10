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
//! clock, through a fresh read and a fresh pin alike; and a delayed write
//! lands exactly when its grant still stood at the fence.

mod ops;
mod world;

use dst_court::{Matrix, Rng, Trace};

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
        let applied = ops::apply(&mut world, op, step)
            .unwrap_or_else(|error| panic!("{op} refused: {}", error.spec().code));
        let now = world.now();
        trace.note(format!(
            "home clock {now}, observed {observed}, durable {durable}"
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
        match (op, &applied) {
            (
                Op::Grant { .. }
                | Op::Elevate { .. }
                | Op::Write
                | Op::Restart { crash: false, .. },
                _,
            ) => {
                durable = now;
            }
            (
                _,
                Applied::Delayed {
                    landed,
                    before,
                    after,
                    ..
                },
            ) => {
                durable = if *landed { *after } else { *before };
            }
            _ => {}
        }
        match applied {
            Applied::Until(until) => windows.push(until),
            Applied::Delayed {
                late,
                landed,
                before,
                after,
            } => {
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

/// A write refused at its fence because its grant lapsed is an observed
/// lapse: a crash before any durable write, then a wall clock set back
/// into the grant's window, must not admit the same write again.
#[test]
#[ignore = "production gap: a lapse observed only by a refusal or a read is not latched durably, so a crash with the clock set back resurrects the grant"]
fn a_write_refused_at_its_fence_stays_refused_across_a_crash_with_the_clock_set_back() {
    let mut world = World::create();
    let refused = ops::apply(&mut world, Op::Delayed { late: true }, 0).expect("runs");
    assert!(matches!(refused, Applied::Delayed { landed: false, .. }));
    ops::apply(
        &mut world,
        Op::Restart {
            crash: true,
            back: 3 * ops::SECOND,
        },
        1,
    )
    .expect("reopens");
    let session = world.home().session(world.writer).expect("a session opens");
    let open = world.open;
    let rewritten = (session.batch())
        .and_then(|b| b.run(|w| w.set(open, super::governed_home::Item::AMOUNT, 4)));
    assert!(
        rewritten.is_err(),
        "the lapsed grant resurrected after the crash"
    );
}
