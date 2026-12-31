//! A live window over settled rows is told only of rows that were or are
//! inside it, and of every change to what is left undecided.
use super::*;
use worth_query_host::{Frame, Pace, Session};
use worth_query_ops::LiveSettled;
use worth_query_ops::OpsSessionExt;

fn edit(session: &Session<Assembly>, ops: Vec<AssemblyOp>) -> AssemblyOut {
    session
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        }))
        .unwrap()
        .executed()
        .unwrap()
        .0
}

fn polled(live: &mut LiveSettled<PlacedPath>) -> (usize, usize, usize) {
    match live.poll().unwrap() {
        Frame::Delta(delta) => (delta.changed.len(), delta.removed.len(), delta.gaps.len()),
        Frame::Quiet => (0, 0, 0),
        Frame::Reset(_) | Frame::Pending { .. } => panic!("expected a change or none"),
    }
}

#[test]
fn a_live_window_sleeps_through_edits_outside_its_box_and_wakes_for_a_coverage_gap() {
    let home = open(&RamDisk::new(), Arc::default());
    let who = principal(&home, "editor", EDITOR);
    let session = home.session(who).unwrap();
    let seeded = edit(
        &session,
        vec![AssemblyOp::SeedRootWithSteps {
            size: 1,
            offsets: vec![2, 42],
        }],
    );
    let (root, moving, resting) = (seeded.roots[0], seeded.steps[0], seeded.steps[1]);
    let probe = (root, area(42));
    let mut live = (session.live_settled::<ProjectedAreas>(probe, Pace::immediate())).unwrap();
    let Frame::Reset(page) = live.poll().unwrap() else {
        panic!("missing first page")
    };
    assert_eq!(page.complete().unwrap().len(), 1);
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    (live.notifications())
        .on_dirty(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
    let place = |step, offset| {
        edit(&session, vec![AssemblyOp::SetStepOffset { step, offset }]);
    };
    for offset in 3..9 {
        place(moving, offset);
    }
    assert_eq!(wakes.load(Ordering::Relaxed), 0, "outside before and after");
    assert_eq!(polled(&mut live), (0, 0, 0));

    place(moving, 42);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    assert_eq!(polled(&mut live), (1, 0, 0), "it entered the box");
    place(moving, 5);
    assert_eq!(wakes.load(Ordering::Relaxed), 2);
    assert_eq!(polled(&mut live), (0, 1, 0), "it left the box");

    place(moving, -1);
    assert_eq!(wakes.load(Ordering::Relaxed), 3, "its place is undecided");
    assert_eq!(polled(&mut live), (0, 0, 1));
    place(resting, 43);
    assert_eq!(polled(&mut live), (0, 1, 1), "the gap still stands");
}
