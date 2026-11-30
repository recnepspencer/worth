//! A view lists an owner's children in key order, as the decision reader does.
use super::{Sketches, Store};

fn assert_listed(sketches: &Sketches, sketch: u64, expected: &[&str]) {
    let listed = sketches.list(sketch);
    assert_eq!(listed.view, expected);
    assert_eq!(listed.decision_reader, expected);
}

#[test]
fn children_list_in_key_order_under_their_own_owner_across_edits_and_reopen() {
    let sketches = Sketches::open(Store::Directory, "ordering");
    assert_listed(&sketches, 1, &[]);

    sketches.draw(1, &["m", "z"]);
    sketches.draw(2, &["n"]);
    sketches.draw(1, &["a", "M"]);
    assert_listed(&sketches, 1, &["M", "a", "m", "z"]);
    assert_listed(&sketches, 2, &["n"]);

    sketches.rename(1, "a", "q", 1);
    assert_listed(&sketches, 1, &["M", "m", "q", "z"]);

    let sketches = sketches.reopen();
    assert_listed(&sketches, 1, &["M", "m", "q", "z"]);
    assert_listed(&sketches, 2, &["n"]);
}
