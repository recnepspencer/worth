//! Prefer-richer fields: a one-sided change stands, a written value beats a
//! cleared or absent one, and only two different written values conflict.
use proptest::prelude::*;
use worth_merge::{reconcile_prefer_richer, FieldPresence, RicherOutcome, Winner};

fn present(bytes: &[u8]) -> FieldPresence {
    FieldPresence::Present(bytes.to_vec())
}

/// The state a merge keeps, or `None` for a conflict.
fn merged(
    base: &FieldPresence,
    target: &FieldPresence,
    source: &FieldPresence,
) -> Option<FieldPresence> {
    match reconcile_prefer_richer(base, target, source) {
        RicherOutcome::Merged(Winner::Target) => Some(target.clone()),
        RicherOutcome::Merged(Winner::Source) => Some(source.clone()),
        RicherOutcome::Conflict => None,
    }
}

#[test]
fn a_written_value_beats_a_concurrent_clear_or_absence() {
    let (absent, clear) = (FieldPresence::Absent, FieldPresence::Clear);
    assert_eq!(merged(&absent, &present(b"v"), &clear), Some(present(b"v")));
    assert_eq!(merged(&clear, &absent, &present(b"v")), Some(present(b"v")));
    assert_eq!(
        merged(&present(b"u"), &clear, &present(b"v")),
        Some(present(b"v"))
    );
}

#[test]
fn a_one_sided_clear_stands() {
    let base = present(b"v");
    assert_eq!(
        merged(&base, &FieldPresence::Clear, &base),
        Some(FieldPresence::Clear)
    );
}

#[test]
fn a_one_sided_edit_of_a_written_value_stands() {
    let base = present(b"v1");
    assert_eq!(merged(&base, &base, &present(b"v2")), Some(present(b"v2")));
}

#[test]
fn only_two_different_written_values_conflict() {
    let base = FieldPresence::Absent;
    assert_eq!(
        reconcile_prefer_richer(&base, &present(b"a"), &present(b"b")),
        RicherOutcome::Conflict
    );
    assert_eq!(
        merged(&base, &present(b"a"), &present(b"a")),
        Some(present(b"a"))
    );
    let (clear, absent) = (FieldPresence::Clear, FieldPresence::Absent);
    assert_eq!(
        merged(&present(b"v"), &clear, &absent),
        Some(FieldPresence::Clear)
    );
}

fn small_presence() -> impl Strategy<Value = FieldPresence> {
    prop_oneof![
        Just(FieldPresence::Absent),
        Just(FieldPresence::Clear),
        prop::collection::vec(0u8..2, 0..2).prop_map(FieldPresence::Present),
    ]
}

proptest! {
    #[test]
    fn exchanging_sides_keeps_the_same_answer(
        base in small_presence(), a in small_presence(), b in small_presence(),
    ) {
        prop_assert_eq!(merged(&base, &a, &b), merged(&base, &b, &a));
    }

    #[test]
    fn merging_a_state_with_itself_keeps_it(base in small_presence(), a in small_presence()) {
        prop_assert_eq!(merged(&base, &a, &a.clone()), Some(a));
    }

    #[test]
    fn a_conflict_means_both_sides_wrote_different_values(
        base in small_presence(), a in small_presence(), b in small_presence(),
    ) {
        let both_wrote = matches!((&a, &b), (FieldPresence::Present(_), FieldPresence::Present(_)))
            && a != b && a != base && b != base;
        prop_assert_eq!(merged(&base, &a, &b).is_none(), both_wrote);
    }
}
