//! The pure draft check rejects unresolved choices and non-surviving ends.

use worth_merge_algebra::lifecycle_resolution::validate_restorations;

#[test]
fn every_conflict_and_owned_endpoint_must_be_ready() {
    let edges = [(0, 1), (2, 1)];
    assert!(validate_restorations(
        &[true, true],
        &edges,
        &[true, true, true]
    ));
    assert!(!validate_restorations(
        &[true, false],
        &edges,
        &[true, true, true]
    ));
    assert!(!validate_restorations(
        &[true, true],
        &edges,
        &[true, false, true]
    ));
    assert!(!validate_restorations(
        &[true, true],
        &edges,
        &[true, true, false]
    ));
}

#[test]
fn an_invalid_child_or_parent_index_is_refused_without_indexing_it() {
    let survives = [true, true];
    assert!(!validate_restorations(
        &[true],
        &[(0, 1), (2, 0)],
        &survives
    ));
    assert!(!validate_restorations(
        &[true],
        &[(0, 1), (0, usize::MAX)],
        &survives
    ));
}
