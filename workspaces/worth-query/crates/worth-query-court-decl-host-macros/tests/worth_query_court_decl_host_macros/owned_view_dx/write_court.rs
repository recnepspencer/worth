//! A child found by its owner-scoped key is the one the candidate writes.
use super::reads::Found;
use super::{Sketches, Store};

fn writes_only_the_found_child(store: Store, label: &str) {
    let sketches = Sketches::open(store, label);
    sketches.draw(1, &["line", "arc"]);
    sketches.draw(2, &["arc"]);

    sketches.solve(1, "line", b"line certificate").unwrap();
    sketches.solve(2, "arc", b"arc certificate").unwrap();
    assert!(sketches.solve(2, "line", b"refused").is_err());

    let sketches = sketches.reopen();
    let found = |sketch, key| sketches.inspect(sketch, key);
    assert_eq!(
        found(1, "line"),
        Found::Constrained(b"line certificate".to_vec())
    );
    assert_eq!(found(2, "line"), Found::Absent);
    // The two sketches hold the same key in different elements.
    assert_eq!(found(1, "arc"), Found::Unsolved);
    assert_eq!(
        found(2, "arc"),
        Found::Constrained(b"arc certificate".to_vec())
    );

    sketches.rename(2, "arc", "line", 3);
    let sketches = sketches.reopen();
    assert_eq!(sketches.inspect(2, "arc"), Found::Absent);
    assert_eq!(
        sketches.inspect(2, "line"),
        Found::Constrained(b"arc certificate".to_vec())
    );
}

#[test]
fn a_found_child_takes_content_and_a_case_in_memory() {
    writes_only_the_found_child(Store::Memory, "write-memory");
}

#[test]
fn a_found_child_takes_content_and_a_case_across_directory_reopen() {
    writes_only_the_found_child(Store::Directory, "write-directory");
}

fn cascades_owned_children_holding_unit_and_populated_cases(store: Store, label: &str) {
    let sketches = Sketches::open(store, label);
    sketches.draw(1, &["unsolved-unit", "constrained-populated"]);
    sketches.draw(2, &["survivor-unit"]);
    sketches
        .solve(1, "constrained-populated", b"cascade certificate")
        .unwrap();

    assert_eq!(sketches.inspect(1, "unsolved-unit"), Found::Unsolved);
    assert_eq!(
        sketches.inspect(1, "constrained-populated"),
        Found::Constrained(b"cascade certificate".to_vec())
    );
    assert_eq!(sketches.count_elements("unsolved-unit"), 1);
    assert_eq!(sketches.count_elements("constrained-populated"), 1);
    assert_eq!(sketches.count_elements("survivor-unit"), 1);

    sketches
        .retire_sketch(1)
        .expect("retiring a sketch cascades owned unit and populated one-of children");
    assert!(
        sketches
            .session()
            .run(super::reads::ListElements { sketch: 1 })
            .is_err(),
        "retired sketch must not resolve"
    );
    // Observe both cascaded elements independently of the deleted sketch so
    // surviving orphan elements cannot hide behind Sketch(1)'s absence.
    assert_eq!(sketches.count_elements("unsolved-unit"), 0);
    assert_eq!(sketches.count_elements("constrained-populated"), 0);
    assert_eq!(sketches.count_elements("survivor-unit"), 1);

    let sketches = sketches.reopen();
    assert!(sketches
        .session()
        .run(super::reads::ListElements { sketch: 1 })
        .is_err());
    assert_eq!(sketches.count_elements("unsolved-unit"), 0);
    assert_eq!(sketches.count_elements("constrained-populated"), 0);
    assert_eq!(sketches.count_elements("survivor-unit"), 1);
    assert_eq!(sketches.inspect(2, "survivor-unit"), Found::Unsolved);
}

#[test]
fn cascading_owner_retirement_clears_unit_and_populated_one_of_children() {
    cascades_owned_children_holding_unit_and_populated_cases(Store::Memory, "cascade-unit-memory");
    cascades_owned_children_holding_unit_and_populated_cases(
        Store::Directory,
        "cascade-unit-directory",
    );
}
