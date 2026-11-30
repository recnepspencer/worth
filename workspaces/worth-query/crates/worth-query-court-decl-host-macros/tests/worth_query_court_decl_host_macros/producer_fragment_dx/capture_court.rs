//! What a producer's capture reads through its fragment door.
use super::element::Solved;
use super::probe::{self, Armed, Fault, Refused};
use super::*;

fn captured(sketches: &Sketches) -> String {
    sketches.outline().expect("the outline exists").captured
}

fn runs(sketches: &Sketches) -> u64 {
    sketches.outline().expect("the outline exists").runs
}

#[test]
fn a_capture_reads_cases_content_and_owned_children_on_either_store() {
    for store in [Store::Memory, Store::Directory] {
        let sketches = Sketches::open(store, "capture");
        sketches.draw(&["b", "a"]);
        assert_eq!(
            captured(&sketches),
            "1/a#2=unsolved, 1/b#1=unsolved",
            "{store:?}"
        );
        sketches.solve("a", Solved::Approximate(7));
        sketches.solve("b", constrained("tangent"));
        let solved = "1/a#2=approximate 7, 1/b#1=constrained tangent";
        assert_eq!(captured(&sketches), solved, "{store:?}");

        let sketches = sketches.reopen();
        assert_eq!(captured(&sketches), solved, "{store:?}");
        sketches.solve("a", constrained("normal"));
        assert_eq!(
            captured(&sketches),
            "1/a#2=constrained normal, 1/b#1=constrained tangent",
            "{store:?}"
        );
    }
}

#[test]
fn an_outline_reruns_for_what_its_capture_read_and_nothing_else() {
    for store in [Store::Memory, Store::Directory] {
        let sketches = Sketches::open(store, "dependency");
        sketches.draw(&["a"]);
        assert_eq!(runs(&sketches), 1, "{store:?}: the first run creates it");
        sketches.stamp(5);
        assert_eq!(runs(&sketches), 1, "{store:?}: no capture reads a stamp");
        sketches.solve("a", Solved::Approximate(3));
        assert_eq!(runs(&sketches), 2, "{store:?}: a case changed");
        sketches.draw(&["b"]);
        assert_eq!(runs(&sketches), 3, "{store:?}: a child was added");
        sketches.stamp(6);
        assert_eq!(runs(&sketches), 3, "{store:?}: no capture reads a stamp");
    }
}

#[test]
fn a_capture_that_discards_a_refused_read_publishes_nothing() {
    for store in [Store::Memory, Store::Directory] {
        let neighbour = Sketches::open(Store::Memory, "capture-neighbour");
        let sketches = Sketches::open(store, "sticky");
        sketches.draw(&["a"]);
        let faults = [
            (Armed::Capture(Fault::Undeclared), Refused::Undeclared),
            (Armed::Capture(Fault::SketchOfAnotherHome), Refused::Foreign),
            (Armed::Capture(Fault::AbsentSketch), Refused::Absent),
            (Armed::AbsentFragment, Refused::NotInstalled),
        ];
        for (next, (armed, refused)) in (1..).zip(faults) {
            // The neighbour's capture is the last this thread kept.
            neighbour.draw(&[&format!("n{next}")]);
            let before = sketches.outline();
            probe::arm(armed);
            assert_refused(sketches.try_solve("a", Solved::Approximate(next)));
            assert_eq!(probe::met(), refused, "{store:?} {armed:?}");
            assert_eq!(sketches.outline(), before, "{store:?} {armed:?}");

            // The same edit without the fault is published.
            sketches.solve("a", Solved::Approximate(next));
            assert_eq!(
                captured(&sketches),
                format!("1/a#1=approximate {next}"),
                "{store:?} {armed:?}"
            );
        }
    }
}
