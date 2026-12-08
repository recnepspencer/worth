//! Text: Unicode-scalar counting and ASCII case-insensitive matching that is
//! exact over folded text, String-only, and metered like exact matching.

use proptest::prelude::*;
use worth_expr::{ExpressionInputs, ExpressionSchema, ExpressionType, ExpressionValue, Resource};

use super::fixtures::{admit_in, int, stepped, text, value};

fn schema() -> ExpressionSchema {
    ExpressionSchema::builder()
        .operand("text", ExpressionType::String)
        .and_then(|builder| builder.operand("probe", ExpressionType::String))
        .and_then(|builder| builder.operand("raw", ExpressionType::Bytes))
        .expect("fixture operands are valid")
        .build()
}

fn inputs(text: &str, probe: &str) -> ExpressionInputs {
    ExpressionInputs::builder(&schema())
        .bind("text", ExpressionValue::string(text))
        .and_then(|builder| builder.bind("probe", ExpressionValue::string(probe)))
        .and_then(|builder| builder.bind("raw", ExpressionValue::bytes(text.as_bytes().to_vec())))
        .expect("fixture inputs conform")
        .build()
}

/// `(result, semantic work, suspensions)` of a run sliced at `quantum`.
fn matched(source: &str, text: &str, probe: &str, quantum: u64) -> (bool, u64, u64) {
    let admitted =
        admit_in(&schema(), source).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    let (evaluation, suspensions) = stepped(&admitted, &inputs(text, probe), quantum);
    let work = evaluation.cost().used(Resource::SemanticWork);
    let value = evaluation.into_result().expect("evaluates");
    (value.as_bool().expect("Bool result"), work, suspensions)
}

const OPERATIONS: [(&str, &str); 3] = [
    (
        "contains_ignore_ascii_case(text, probe)",
        "contains(text, probe)",
    ),
    (
        "starts_with_ignore_ascii_case(text, probe)",
        "starts_with(text, probe)",
    ),
    (
        "ends_with_ignore_ascii_case(text, probe)",
        "ends_with(text, probe)",
    ),
];

fn folded_oracle(operation: usize, text: &str, probe: &str) -> bool {
    let (text, probe) = (text.to_ascii_lowercase(), probe.to_ascii_lowercase());
    match operation {
        0 => text.contains(&probe),
        1 => text.starts_with(&probe),
        _ => text.ends_with(&probe),
    }
}

#[test]
fn text_counts_and_slices_unicode_scalars() {
    assert_eq!(value(r#"length("héllo")"#), int(5));
    assert_eq!(
        value(r#"slice("héllo", 1, 3)"#),
        ExpressionValue::some(text("él"))
    );
    assert_eq!(value(r#"slice("héllo", 3, 9)"#), ExpressionValue::none());
    assert_eq!(
        value(r#"contains("engineering", "gin")"#),
        ExpressionValue::bool(true)
    );
    assert_eq!(
        value(r#"starts_with("engineering", "engine")"#),
        ExpressionValue::bool(true)
    );
    assert_eq!(
        value(r#"ends_with("ring", "engineering")"#),
        ExpressionValue::bool(false)
    );
    assert_eq!(value(r#""abc" < "abd""#), ExpressionValue::bool(true));
}

#[test]
fn folding_is_ascii_only_and_string_only() {
    let cases = [
        ("Stainless STEEL", "steel", [true, false, true]),
        ("Café CRÈME", "café crÈme", [true, true, true]),
        ("ÉCOLE", "école", [false, false, false]),
        ("Straße", "STRASSE", [false, false, false]),
        ("", "", [true, true, true]),
        ("abc", "ABCD", [false, false, false]),
    ];
    for (text, probe, expected) in cases {
        for ((folded, _), expected) in OPERATIONS.iter().zip(expected) {
            assert_eq!(
                matched(folded, text, probe, u64::MAX).0,
                expected,
                "{folded} {text:?} {probe:?}"
            );
        }
    }
    for source in [
        "contains_ignore_ascii_case(raw, raw)",
        "starts_with_ignore_ascii_case(text, raw)",
        "ends_with_ignore_ascii_case(text)",
    ] {
        assert!(
            admit_in(&schema(), source).is_err(),
            "{source} must be refused"
        );
    }
}

#[test]
fn a_long_match_suspends_and_resumes_mid_scan_without_changing_its_bill() {
    let haystack = format!("{}NEEDLE-in-HAYSTACK", "x".repeat(200));
    for (folded, exact) in OPERATIONS {
        let whole = matched(folded, &haystack, "needle-IN-haystack", u64::MAX);
        let sliced = matched(folded, &haystack, "needle-IN-haystack", 1);
        assert_eq!((sliced.0, sliced.1), (whole.0, whole.1), "{folded}");
        assert!(sliced.2 > 0, "{folded} suspended at least once");
        let lowered = matched(
            exact,
            &haystack.to_ascii_lowercase(),
            "needle-in-haystack",
            u64::MAX,
        );
        assert_eq!(
            (whole.0, whole.1),
            (lowered.0, lowered.1),
            "{folded} bills like {exact}"
        );
    }
}

fn mixed_case_text() -> impl Strategy<Value = String> {
    proptest::string::string_regex("[aAbBzZ0_é]{0,40}").expect("valid regex")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn folded_matching_equals_exact_matching_over_folded_text_at_equal_cost(
        text in mixed_case_text(),
        probe in mixed_case_text().prop_map(|probe| probe.chars().take(12).collect::<String>()),
        quantum in 0_u64..6,
    ) {
        let (lower_text, lower_probe) = (text.to_ascii_lowercase(), probe.to_ascii_lowercase());
        for (operation, (folded, exact)) in OPERATIONS.iter().enumerate() {
            let whole = matched(folded, &text, &probe, u64::MAX);
            let sliced = matched(folded, &text, &probe, quantum);
            let lowered = matched(exact, &lower_text, &lower_probe, u64::MAX);
            prop_assert_eq!(whole.0, folded_oracle(operation, &text, &probe));
            prop_assert_eq!((sliced.0, sliced.1), (whole.0, whole.1));
            prop_assert_eq!((whole.0, whole.1), (lowered.0, lowered.1));
        }
    }
}
