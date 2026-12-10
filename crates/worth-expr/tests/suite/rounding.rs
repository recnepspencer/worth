//! The built-in `Rounding` enum: each declared variant selects exactly its
//! own mode in `quantize` and `decimal_div`, and no other value reaches them.
//! Expected values are written from the rounding rules.

use worth_expr::{Error, ExpressionInputs, ExpressionSchema, ExpressionType, ExpressionValue};

use super::fixtures::{decimal, nominal, refusal, value};

/// `(variant, [1.25, -1.25, 1.35] rounded to one place)`. The rows differ
/// pairwise, so a variant decoded as any other mode changes some result.
const MODES: [(&str, [&str; 3]); 4] = [
    ("NearestEven", ["1.2", "-1.2", "1.4"]),
    ("TowardZero", ["1.2", "-1.2", "1.3"]),
    ("TowardPositive", ["1.3", "-1.2", "1.4"]),
    ("TowardNegative", ["1.2", "-1.3", "1.3"]),
];

#[test]
fn every_rounding_variant_round_trips_to_its_own_mode() {
    for (mode, expected) in MODES {
        for (input, rounded) in ["1.25", "-1.25", "1.35"].into_iter().zip(expected) {
            assert_eq!(
                value(&format!(
                    r#"quantize(decimal("{input}"), 1, Rounding::{mode})"#
                )),
                decimal(rounded),
                "quantize {input} by {mode}"
            );
            assert_eq!(
                value(&format!(
                    r#"decimal_div(decimal("{input}"), decimal("1"), 1, Rounding::{mode})"#
                )),
                decimal(rounded),
                "decimal_div {input} by {mode}"
            );
        }
    }
}

#[test]
fn an_undeclared_rounding_mode_never_reaches_evaluation() {
    assert!(matches!(
        refusal(r#"quantize(price, 1, Rounding::AwayFromZero)"#),
        Error::UnknownBinding { .. }
    ));
    let schema = ExpressionSchema::builder()
        .operand("mode", ExpressionType::Enum(nominal("Rounding")))
        .expect("an operand may name the built-in enum")
        .build();
    let bound = ExpressionInputs::builder(&schema).bind(
        "mode",
        ExpressionValue::variant(u32::try_from(MODES.len()).expect("small")),
    );
    assert!(bound.is_err(), "a variant past the declared modes binds");
}
