//! What an admitted boolean requires of single operands: a comparison with
//! a literal among its root conjuncts, and nothing any other form implies.

use super::fixtures::admit;
use worth_expr::{BoundComparison as Is, BoundLiteral as Literal};

fn bounds(source: &str) -> Vec<(String, Is, Literal)> {
    admit(source)
        .unwrap_or_else(|error| panic!("{source}: {error:?}"))
        .operand_bounds()
        .iter()
        .map(|b| (b.operand().to_owned(), b.comparison(), b.literal().clone()))
        .collect()
}

fn count(comparison: Is, value: i128) -> (String, Is, Literal) {
    ("count".to_owned(), comparison, Literal::Integer(value))
}

#[test]
fn every_root_conjunct_comparing_an_operand_with_a_literal_is_a_bound() {
    assert_eq!(bounds("count == 1"), [count(Is::Equal, 1)]);
    // A literal on the left reads as the mirrored comparison.
    assert_eq!(
        bounds("(-3 <= count && width > 1.0) && 9 > count"),
        [count(Is::GreaterEqual, -3), count(Is::Less, 9)]
    );
    assert_eq!(
        bounds("ready && count >= 2"),
        [
            ("ready".to_owned(), Is::Equal, Literal::Bool(true)),
            count(Is::GreaterEqual, 2)
        ]
    );
    assert_eq!(
        bounds("!ready"),
        [("ready".to_owned(), Is::Equal, Literal::Bool(false))]
    );
}

#[test]
fn a_condition_the_whole_can_hold_without_is_never_a_bound() {
    for source in [
        "count == 1 || ready",
        "count != 1",
        "!(count == 1)",
        "ready ? count == 1 : count == 2",
        "count + 1 == 2",
        "count == count",
        "width == 1.0",
    ] {
        assert_eq!(bounds(source), [], "{source}");
    }
}
