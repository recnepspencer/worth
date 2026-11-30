//! What a producer reads of its previous publication through its fragment door.
use super::element::Solved;
use super::probe::{self, Armed, Fault, Refused};
use super::*;

fn outline(sketches: &Sketches) -> (String, String) {
    let outline = sketches.outline().expect("the outline exists");
    (outline.predecessor, outline.captured)
}

#[test]
fn a_predecessor_view_reads_what_the_previous_run_consumed() {
    for store in [Store::Memory, Store::Directory] {
        let sketches = Sketches::open(store, "predecessor");
        sketches.draw(&["b", "a"]);
        assert_eq!(outline(&sketches).0, "unavailable", "{store:?}");

        // Unit, payload and content cases are each read as they were.
        let mut previous = outline(&sketches).1;
        for (key, solved) in [
            ("a", Solved::Approximate(7)),
            ("b", constrained("tangent")),
            ("a", constrained("normal")),
            ("b", Solved::Approximate(2)),
        ] {
            sketches.solve(key, solved);
            let (predecessor, captured) = outline(&sketches);
            assert_eq!(predecessor, previous, "{store:?}");
            assert_ne!(captured, previous, "{store:?}");
            previous = captured;
        }

        // A child the previous run did not hold is absent from its view.
        sketches.draw(&["c"]);
        assert_eq!(outline(&sketches).0, previous, "{store:?}");
    }
}

#[test]
fn a_reopened_home_reads_its_next_predecessor_again() {
    let sketches = Sketches::open(Store::Directory, "predecessor-reopen");
    sketches.draw(&["a"]);
    sketches.solve("a", constrained("tangent"));
    let before = outline(&sketches).1;
    assert_eq!(before, "1/a#1=constrained tangent");

    let sketches = sketches.reopen();
    sketches.solve("a", Solved::Approximate(4));
    let (predecessor, warm) = outline(&sketches);
    assert_eq!(predecessor, "unavailable", "no basis outlives its process");
    assert_eq!(warm, "1/a#1=approximate 4");
    sketches.solve("a", constrained("normal"));
    assert_eq!(outline(&sketches).0, warm);
}

#[test]
fn a_refused_predecessor_read_refuses_the_edit() {
    for store in [Store::Memory, Store::Directory] {
        let neighbour = Sketches::open(Store::Memory, "predecessor-neighbour");
        neighbour.draw(&["n"]);
        let sketches = Sketches::open(store, "predecessor-refusal");
        sketches.draw(&["a"]);
        let faults = [
            (Armed::NarrowPredecessor, Refused::Undeclared),
            (Armed::Predecessor(Fault::Undeclared), Refused::Undeclared),
            (
                Armed::Predecessor(Fault::SketchOfAnotherHome),
                Refused::Foreign,
            ),
        ];
        for (next, (armed, refused)) in (1..).zip(faults) {
            // The neighbour's predecessor is the last this thread kept.
            neighbour.solve("n", Solved::Approximate(next));
            let before = sketches.outline();
            probe::arm(armed);
            assert_refused(sketches.try_solve("a", Solved::Approximate(next)));
            assert_eq!(probe::met(), refused, "{store:?} {armed:?}");
            assert_eq!(sketches.outline(), before, "{store:?} {armed:?}");

            // The same edit without the fault is published.
            sketches.solve("a", Solved::Approximate(next));
            assert_eq!(
                outline(&sketches).1,
                format!("1/a#1=approximate {next}"),
                "{store:?} {armed:?}"
            );
        }
    }
}
