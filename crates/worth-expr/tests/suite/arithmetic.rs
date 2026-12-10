//! Checked integer, exact decimal, correctly rounded float, quantity and bus
//! arithmetic. Expected values are written from the language rules, never
//! read back from the evaluator.

use worth_expr::{Error, ExpressionType, ExpressionValue, IntegerType};

use super::fixtures::{
    admitted_type, decimal, evaluation_refusal, float, int, length, meters, refusal, value,
};

#[test]
fn integers_are_checked_and_truncate_toward_zero() {
    assert_eq!(value("count + 1"), int(8));
    assert_eq!(value("count / 2"), int(3));
    assert_eq!(value("-7 / 2"), int(-3));
    assert_eq!(value("-7 % 3"), int(-1));
    assert_eq!(value("abs(small)"), int(3));
    assert_eq!(value("-small"), int(3));
    assert_eq!(value("clamp(count, 0, 5)"), int(5));
    assert!(matches!(
        evaluation_refusal("9223372036854775807 + 1"),
        Error::ArithmeticOverflow { .. }
    ));
    assert!(matches!(
        evaluation_refusal("exact_cast<Int32>(count * 1000000000)"),
        Error::ArithmeticOverflow { .. }
    ));
    assert!(matches!(
        evaluation_refusal("count / 0"),
        Error::DivisionByZero { .. }
    ));
    assert!(matches!(
        evaluation_refusal("count % 0"),
        Error::DivisionByZero { .. }
    ));
    assert!(matches!(
        evaluation_refusal("clamp(1, 5, 0)"),
        Error::Bounds { .. }
    ));
}

#[test]
fn mixed_numeric_types_need_explicit_casts() {
    assert!(matches!(
        refusal("count + small"),
        Error::TypeMismatch { .. }
    ));
    assert!(matches!(
        refusal("count + width"),
        Error::TypeMismatch { .. }
    ));
    assert!(matches!(
        refusal("price + width"),
        Error::TypeMismatch { .. }
    ));
    assert!(matches!(refusal("ready + 1"), Error::TypeMismatch { .. }));
    assert_eq!(
        admitted_type("exact_cast<Int32>(count)"),
        ExpressionType::Integer(IntegerType::Int32)
    );
    assert!(matches!(
        refusal("exact_cast<Int64>(count)"),
        Error::FunctionContractMismatch { .. }
    ));
    assert_eq!(
        admitted_type("rounded_cast<Float32>(width)"),
        ExpressionType::Float32
    );
    assert_eq!(value("exact_cast<Int64>(small) + count"), int(4));
}

#[test]
fn decimals_are_exact_and_round_only_where_named() {
    assert_eq!(
        value(r#"decimal("1.10") + decimal("2.205")"#),
        decimal("3.305")
    );
    assert_eq!(value(r#"price * decimal("3")"#), decimal("59.97"));
    assert_eq!(
        value(r#"decimal("0.1") + decimal("0.2") == decimal("0.3")"#),
        ExpressionValue::bool(true)
    );
    assert_eq!(
        value(r#"decimal_div(decimal("1"), decimal("3"), 4, Rounding::NearestEven)"#),
        decimal("0.3333")
    );
    assert_eq!(
        value(r#"quantize(decimal("2.345"), 2, Rounding::NearestEven)"#),
        decimal("2.34")
    );
    assert_eq!(
        value(r#"quantize(decimal("-2.345"), 2, Rounding::TowardNegative)"#),
        decimal("-2.35")
    );
    assert!(matches!(
        evaluation_refusal(r#"decimal_div(decimal("1"), decimal("0"), 2, Rounding::TowardZero)"#),
        Error::DivisionByZero { .. }
    ));
    let largest = "99999999999999999999999999999999999999";
    assert!(matches!(
        evaluation_refusal(&format!(r#"decimal("{largest}") + decimal("1")"#)),
        Error::ArithmeticOverflow { .. }
    ));
    assert!(matches!(
        refusal(r#"decimal("0.0000000000000000001")"#),
        Error::InvalidValue { .. }
    ));
    // Redundant zeros never count toward the digit or scale bounds.
    assert_eq!(
        value(r#"decimal("001.5000000000000000000000")"#),
        decimal("1.5")
    );
    assert_eq!(value(r#"decimal("-0.000")"#), decimal("0"));
    for refused in [&format!("{largest}0"), "+1", "1.", ".5", "1e3"] {
        assert!(
            matches!(
                refusal(&format!(r#"decimal("{refused}")"#)),
                Error::InvalidValue { .. }
            ),
            "{refused}"
        );
    }
}

#[test]
fn floats_round_once_and_refuse_non_finite_results() {
    assert_eq!(value("width * 2.0 - depth"), float(4.5));
    assert_eq!(value("sqrt(width * 10.0)"), float(5.0));
    let sum = value("0.1 + 0.2").as_f64().expect("Float64");
    assert_eq!(sum.to_bits(), (0.1_f64 + 0.2_f64).to_bits());
    assert_eq!(value("-0.0 + 0.0").as_f64().map(f64::to_bits), Some(0));
    assert!(matches!(
        evaluation_refusal("1.0 / 0.0"),
        Error::DivisionByZero { .. }
    ));
    assert!(matches!(
        evaluation_refusal("sqrt(-1.0)"),
        Error::ArithmeticDomain { .. }
    ));
    assert!(matches!(
        evaluation_refusal("1e308 * 10.0"),
        Error::ArithmeticOverflow { .. }
    ));
}

#[test]
fn quantities_keep_dimensions_and_convert_at_the_boundary() {
    assert_eq!(
        admitted_type("clear_width - frame.thickness * 2.0"),
        length()
    );
    assert_eq!(value("magnitude(clear_width, mm)"), float(900.0));
    assert_eq!(
        value("quantity(900.0, mm) <= clear_width"),
        ExpressionValue::bool(true)
    );
    assert_eq!(value("clear_width - frame.thickness * 2.0"), meters(0.88));
    assert_eq!(
        value("near(clear_width, quantity(0.9000001, m), quantity(1.0, mm), 0.0)"),
        ExpressionValue::bool(true)
    );
    assert!(matches!(
        refusal("clear_width + width"),
        Error::TypeMismatch { .. }
    ));
    assert!(matches!(
        refusal("quantity(1e400, m)"),
        Error::InvalidValue { .. }
    ));
}

#[test]
fn logic_short_circuits_left_to_right() {
    assert_eq!(
        value("ready || count / 0 == 1"),
        ExpressionValue::bool(true)
    );
    assert_eq!(
        value("!ready && count / 0 == 1"),
        ExpressionValue::bool(false)
    );
    assert!(matches!(
        evaluation_refusal("ready && count / 0 == 1"),
        Error::DivisionByZero { .. }
    ));
    assert_eq!(value("ready ? 1 : count / 0"), int(1));
    assert_eq!(value("let twice = width * 2.0; twice + twice"), float(10.0));
}

#[test]
fn buses_follow_their_widths() {
    let bits = |width, limb| ExpressionValue::bits(width, vec![limb]).expect("fixture bus");
    assert_eq!(
        value(r#"bit_and(bus, bits<8>("00001111"))"#),
        bits(8, 0b0101)
    );
    assert_eq!(value("slice<2, 6>(bus)"), bits(4, 0b1001));
    assert_eq!(
        value(r#"concat(bits<4>("1100"), bits<4>("0011"))"#),
        bits(8, 0b1100_0011)
    );
    assert_eq!(value("shift_left(bus, 1)"), bits(8, 0b0100_1010));
    assert_eq!(value("exact_cast<UInt8>(bus)"), int(0b1010_0101));
    assert!(matches!(
        evaluation_refusal(r#"bits_add(bits<4>("1111"), bits<4>("0001"))"#),
        Error::ArithmeticOverflow { .. }
    ));
    assert_eq!(
        value(r#"wrapping_add(bits<4>("1111"), bits<4>("0001"))"#),
        bits(4, 0)
    );
    assert!(matches!(refusal("slice<4, 9>(bus)"), Error::Bounds { .. }));
    assert!(matches!(
        refusal("extend<5000>(bus)"),
        Error::ResourceExceeded { .. }
    ));
    assert!(matches!(
        refusal(r#"logic4("X") == logic4("X")"#),
        Error::FunctionContractMismatch { .. }
    ));
    assert_eq!(
        value(r#"case_equal(logic4("1X"), logic4("1X"))"#),
        ExpressionValue::bool(true)
    );
}

#[test]
fn evaluation_refusals_carry_their_source_span() {
    let error = evaluation_refusal("count + count / 0");
    let span = error.span().expect("parsed source maps to spans");
    assert_eq!((span.start(), span.end()), (8, 17));
}
