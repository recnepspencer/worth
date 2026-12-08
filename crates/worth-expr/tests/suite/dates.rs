//! Calendar dates: lossless correspondence with the stored date value,
//! calendar ordering, and no arithmetic.

use proptest::prelude::*;
use worth_expr::{Error, ExpressionInputs, ExpressionSchema, ExpressionType, ExpressionValue};
use worth_value::{CivilDate, Value, ValueKind};

use super::fixtures::{admit_in, date, refusal, stepped, value};

fn schema() -> ExpressionSchema {
    ExpressionSchema::builder()
        .operand("due", ExpressionType::Date)
        .and_then(|builder| builder.operand("start", ExpressionType::Date))
        .and_then(|builder| builder.operand("closed", ExpressionType::option(ExpressionType::Date)))
        .expect("fixture operands are valid")
        .build()
}

fn inputs(due: i32, start: i32, closed: Option<i32>) -> ExpressionInputs {
    let day = |days| ExpressionValue::date(CivilDate::from_days_since_unix_epoch(days));
    let closed = closed.map_or_else(ExpressionValue::none, |days| {
        ExpressionValue::some(day(days))
    });
    ExpressionInputs::builder(&schema())
        .bind("due", day(due))
        .and_then(|builder| builder.bind("start", day(start)))
        .and_then(|builder| builder.bind("closed", closed))
        .expect("fixture inputs conform")
        .build()
}

fn evaluated(source: &str, inputs: &ExpressionInputs, quantum: u64) -> (ExpressionValue, u64) {
    let admitted =
        admit_in(&schema(), source).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    let (evaluation, _) = stepped(&admitted, inputs, quantum);
    let work = evaluation.cost().used(worth_expr::Resource::SemanticWork);
    (evaluation.into_result().expect("evaluates"), work)
}

#[test]
fn stored_dates_correspond_losslessly_with_the_date_type() {
    assert_eq!(
        ExpressionType::from_value_kind(ValueKind::Date),
        Ok(ExpressionType::Date)
    );
    for days in [i32::MIN, -1, 0, 20_413, i32::MAX] {
        let stored = CivilDate::from_days_since_unix_epoch(days);
        let value = ExpressionValue::from_value(&Value::Date(stored)).expect("dates correspond");
        assert_eq!(value.as_date(), Some(stored));
    }
    assert_eq!(value("due").as_date(), Some(date("2026-03-01")));
}

#[test]
fn dates_order_by_calendar_day_and_pick_through_min_and_max() {
    let bound = inputs(9, -3, None);
    assert_eq!(
        evaluated("min(due, start)", &bound, u64::MAX).0.as_date(),
        Some(CivilDate::from_days_since_unix_epoch(-3))
    );
    assert_eq!(
        evaluated("max(due, start)", &bound, u64::MAX).0.as_date(),
        Some(CivilDate::from_days_since_unix_epoch(9))
    );
    assert_eq!(
        evaluated("[due, start].map(d, d > start)", &bound, u64::MAX).0,
        ExpressionValue::list(vec![
            ExpressionValue::bool(true),
            ExpressionValue::bool(false)
        ])
    );
}

#[test]
fn dates_have_no_arithmetic_and_compare_only_with_dates() {
    for source in [
        "due + start",
        "due - start",
        "due + 1",
        "due < 3",
        "-due",
        "contains(due, start)",
    ] {
        assert!(
            admit_in(&schema(), source).is_err(),
            "{source} must be refused"
        );
    }
    assert!(matches!(refusal("due < count"), Error::TypeMismatch { .. }));
}

const COMPARISONS: [&str; 6] = [
    "due == start",
    "due != start",
    "due < start",
    "due <= start",
    "due > start",
    "due >= start",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn date_comparisons_follow_calendar_order_under_any_quantum(
        due in any::<i32>(),
        start in any::<i32>(),
        quantum in 0_u64..4,
    ) {
        let expected = [due == start, due != start, due < start, due <= start, due > start, due >= start];
        let bound = inputs(due, start, None);
        for (source, expected) in COMPARISONS.iter().zip(expected) {
            let (whole, work) = evaluated(source, &bound, u64::MAX);
            let (sliced, sliced_work) = evaluated(source, &bound, quantum);
            prop_assert_eq!(whole.as_bool(), Some(expected), "{}", source);
            prop_assert_eq!(sliced, whole);
            prop_assert_eq!(sliced_work, work);
        }
    }

    #[test]
    fn optional_dates_compare_through_explicit_fallbacks(
        due in any::<i32>(),
        start in any::<i32>(),
        closed in proptest::option::of(any::<i32>()),
    ) {
        let source = "(closed ?? start) < due && (closed == none<Date>) == !is_some(closed)";
        let (value, _) = evaluated(source, &inputs(due, start, closed), u64::MAX);
        prop_assert_eq!(value.as_bool(), Some(closed.unwrap_or(start) < due));
    }
}
