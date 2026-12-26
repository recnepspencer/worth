//! The counter policy checks the final value after removing shared contributions.
use worth_merge::{
    reconcile_field, shared_weight, FieldOutcome, FieldSides, MergePolicy, Versions,
};

fn merged(
    base: i64,
    target: i64,
    source: i64,
    overlap: i128,
    minimum: i64,
    maximum: i64,
) -> FieldOutcome {
    let field = FieldSides {
        counts: Versions {
            base,
            target,
            source,
        },
        overlap,
        minimum,
        maximum,
        ..FieldSides::default()
    };
    reconcile_field(MergePolicy::MonotonicCounter, &field)
}

#[test]
fn overlap_is_signed_per_origin_and_removed_once_before_range_checks() {
    for (ours, theirs, common) in [
        (5, 3, 3),
        (-5, -3, -3),
        (3, -3, 0),
        (i128::MIN, i128::MIN, i128::MIN),
    ] {
        assert_eq!(shared_weight(ours, theirs), common);
        assert_eq!(shared_weight(theirs, ours), common);
    }
    assert_eq!(merged(10, 15, 13, 3, 0, 15), FieldOutcome::Count(15));
    assert_eq!(merged(10, 5, 7, -3, 5, 15), FieldOutcome::Count(5));
}

#[test]
fn equal_edits_from_independent_origins_add_but_shared_edits_count_once() {
    for change in [-4, 4] {
        let side = 10 + change;
        assert_eq!(
            merged(10, side, side, 0, 0, 20),
            FieldOutcome::Count(10 + 2 * change)
        );
        assert_eq!(
            merged(
                10,
                side,
                side,
                shared_weight(change.into(), change.into()),
                0,
                20
            ),
            FieldOutcome::Count(side)
        );
    }
}

#[test]
fn extreme_overlap_cannot_wrap_into_the_column_range() {
    for overlap in [i128::MIN, i128::MAX] {
        assert_eq!(
            merged(0, 0, 0, overlap, i64::MIN, i64::MAX),
            FieldOutcome::CounterOutOfRange
        );
    }
    assert_eq!(
        merged(
            i64::MIN,
            i64::MAX,
            i64::MAX,
            i128::from(u64::MAX),
            i64::MIN,
            i64::MAX
        ),
        FieldOutcome::Count(i64::MAX)
    );
}
