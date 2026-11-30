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
