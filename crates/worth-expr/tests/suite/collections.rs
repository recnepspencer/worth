//! Lists, maps, options and comprehensions: order, canonical maps, explicit
//! absence, and the operand reads an evaluation records.

use worth_expr::{Error, ExpressionPathStep, ExpressionReadKind, ExpressionType, ExpressionValue};

use super::fixtures::{
    admitted_type, evaluate, evaluation_refusal, int, length, meters, refusal, text, value,
};

fn ints<const N: usize>(values: [i128; N]) -> ExpressionValue {
    ExpressionValue::list(values.into_iter().map(int).collect())
}

#[test]
fn comprehensions_keep_order_and_nest() {
    assert_eq!(
        admitted_type("members.filter(m, m.material == Material::Steel).map(m, m.thickness)"),
        ExpressionType::list(length())
    );
    assert_eq!(
        value("members.filter(m, m.material == Material::Steel).map(m, m.thickness)"),
        ExpressionValue::list(vec![meters(0.01), meters(0.03)])
    );
    assert_eq!(
        value("members.all(m, m.thickness > quantity(1.0, mm))"),
        ExpressionValue::bool(true)
    );
    assert_eq!(
        value("members.any(m, m.material == Material::Timber)"),
        ExpressionValue::bool(true)
    );
    assert_eq!(
        value("[1, 2, 3].map(x, [1, 2, 3].map(y, x * y))"),
        ExpressionValue::list(vec![ints([1, 2, 3]), ints([2, 4, 6]), ints([3, 6, 9])])
    );
    assert_eq!(value("[3, 1, 2].filter(x, x > 1)"), ints([3, 2]));
    assert_eq!(
        value("[0, 1].any(x, x == 0) || count / 0 == 1"),
        ExpressionValue::bool(true)
    );
}

#[test]
fn ordering_builtins_keep_the_first_tie_and_fold_lists() {
    assert_eq!(value("min(3, count)"), int(3));
    assert_eq!(value("min([3, 1, 2])"), ExpressionValue::some(int(1)));
    assert_eq!(value("max([3, 1, 2])"), ExpressionValue::some(int(3)));
    assert_eq!(value("min([0].filter(x, x > 0))"), ExpressionValue::none());
    assert_eq!(value("sum([1.5, 2.5, 3.0])").as_f64(), Some(7.0));
    assert_eq!(value("[1, 2] != [1, 2, 0]"), ExpressionValue::bool(true));
}

#[test]
fn maps_are_canonical_and_keys_unique() {
    assert_eq!(value(r#"{"b": 2, "a": 1}"#), value(r#"{"a": 1, "b": 2}"#));
    assert_eq!(
        value(r#"get({"b": 2, "a": 1}, "a")"#),
        ExpressionValue::some(int(1))
    );
    assert_eq!(value(r#"get({"b": 2}, "a")"#), ExpressionValue::none());
    assert_eq!(
        value(r#"contains({"b": 2, "a": 1}, "b")"#),
        ExpressionValue::bool(true)
    );
    assert_eq!(value(r#"length({"b": 2, "a": 1, "c": 3})"#), int(3));
    assert_eq!(
        value(r#"entries({"b": 2, "a": 1}).map(e, e.key)"#),
        ExpressionValue::list(vec![text("a"), text("b")])
    );
    assert!(matches!(
        evaluation_refusal(r#"{"a": 1, "b": 2, "a": 3}"#),
        Error::InvalidValue { .. }
    ));
    assert_eq!(value("get([10, 20], 1)"), ExpressionValue::some(int(20)));
    assert_eq!(value("get([10, 20], -1)"), ExpressionValue::none());
    let built =
        ExpressionValue::map(vec![(text("b"), int(2)), (text("a"), int(1))]).expect("unique keys");
    assert_eq!(built, value(r#"{"a": 1, "b": 2}"#));
    assert!(ExpressionValue::map(vec![(text("a"), int(1)), (text("a"), int(2))]).is_err());
}

#[test]
fn absence_is_explicit() {
    assert_eq!(
        value(r#"label ?? "Nothing selected""#),
        text("Nothing selected")
    );
    assert_eq!(value("is_some(label)"), ExpressionValue::bool(false));
    assert_eq!(value(r#"some("x") ?? "y""#), text("x"));
    assert!(matches!(
        evaluation_refusal("unwrap(label)"),
        Error::AbsentValue { .. }
    ));
    assert!(matches!(
        refusal(r#"label + "x""#),
        Error::TypeMismatch { .. }
    ));
}

#[test]
fn evaluations_record_only_the_reads_that_decided_them() {
    let evaluation = evaluate("frame.thickness > quantity(1.0, mm)");
    let reads = evaluation.consumption().reads();
    assert_eq!(reads.len(), 1);
    assert_eq!(
        (reads[0].operand(), reads[0].path()),
        ("frame", &[ExpressionPathStep::Field(0)][..])
    );
    assert_eq!(reads[0].kind(), ExpressionReadKind::Value);

    let evaluation = evaluate("ready || count > 0");
    let operands: Vec<_> = evaluation
        .consumption()
        .reads()
        .iter()
        .map(|read| read.operand())
        .collect();
    assert_eq!(operands, ["ready"]);

    let evaluation = evaluate("is_some(label)");
    assert_eq!(
        evaluation.consumption().reads()[0].kind(),
        ExpressionReadKind::Presence
    );
}
