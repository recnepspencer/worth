//! The built-in `Rounding` enum: each declared variant, written as a literal
//! or bound as an operand, selects exactly its own mode in `quantize` and
//! `decimal_div`, and no other value reaches them.
//! Expected values are written from the rounding rules.

use worth_expr::{
    Error, ExpressionInputs, ExpressionProfile, ExpressionSchema, ExpressionType, ExpressionValue,
};

use super::fixtures::{admit_in, decimal, nominal, refusal, value};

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

/// An operand `mode` typed as the built-in enum, beside a Decimal `amount`.
fn operand_schema() -> ExpressionSchema {
    ExpressionSchema::builder()
        .operand("mode", ExpressionType::Enum(nominal("Rounding")))
        .and_then(|builder| builder.operand("amount", ExpressionType::Decimal))
        .expect("an operand may name the built-in enum")
        .build()
}

fn bind_mode(variant: u32, amount: &str) -> Result<ExpressionInputs, Error> {
    Ok(ExpressionInputs::builder(&operand_schema())
        .bind("mode", ExpressionValue::variant(variant))?
        .bind("amount", decimal(amount))?
        .build())
}

#[test]
fn a_bound_rounding_operand_selects_the_mode_at_its_variant() {
    let schema = operand_schema();
    for source in [
        "quantize(amount, 1, mode)",
        r#"decimal_div(amount, decimal("1"), 1, mode)"#,
    ] {
        let compiled = admit_in(&schema, source)
            .unwrap_or_else(|error| panic!("{source}: {error:?}"))
            .compile();
        for (variant, (mode, expected)) in (0_u32..).zip(MODES) {
            for (input, rounded) in ["1.25", "-1.25", "1.35"].into_iter().zip(expected) {
                let inputs = bind_mode(variant, input).expect("a declared mode binds");
                let result = compiled
                    .evaluate(&inputs, &ExpressionProfile::interactive())
                    .into_result()
                    .unwrap_or_else(|error| panic!("{source} {mode}: {error:?}"));
                assert_eq!(result, decimal(rounded), "{source} {input} by {mode}");
            }
        }
    }
}

#[test]
fn an_undeclared_rounding_mode_never_reaches_evaluation() {
    assert!(matches!(
        refusal(r#"quantize(price, 1, Rounding::AwayFromZero)"#),
        Error::UnknownBinding { .. }
    ));
    let past_last = u32::try_from(MODES.len()).expect("four modes");
    for variant in [past_last, u32::MAX] {
        assert!(
            matches!(bind_mode(variant, "1.25"), Err(Error::TypeMismatch { .. })),
            "variant {variant} bound as a Rounding mode"
        );
    }
}
